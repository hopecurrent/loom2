//! One contract every place passes (decision 0035, point 5).
//!
//! **`STOL-host`.** A stol is the same stol wherever it runs. This file is the
//! list of what a host does, case by case, and the one way each is checked;
//! each place runs every case against itself:
//!
//! - the host alone, over a store in memory (`crates/host/tests/contract.rs`);
//! - the laptop's adapter, over HTTP (`crates/server/tests/contract.rs`);
//! - the Worker's adapter, natively (`crates/worker/tests/contract.rs`).
//!
//! Each of those test files includes this one by its path. It is a test's
//! file, not a module of `stol-host`: no build but a test's holds it, so the
//! release build, the WebAssembly build and the coverage of the code are
//! what they were.
//!
//! **A case** ([`Case`]) is the steps taken, in order ([`Step`]): a request
//! sent and the reply it must get, time let pass, the commands started let
//! end, or the store told to fail a write. After the steps, what must have
//! come back: each event said, in order; each command started, with the
//! record it was handed; and what `GET /records` says.
//!
//! **A place** ([`Place`]) is how the steps are taken: by direct calls on
//! the host alone, over HTTP and with real time and real processes on the
//! laptop, by the Worker's own calls with its SQLite on the Worker. Each
//! case is written so that each place can take its steps honestly:
//!
//! - **Commands.** A state's command is one of five leaves ([`LEAVES`],
//!   [`ABSENT`]), and each ends one way ([`Ends`]): `true`, `exit 3`, a
//!   sleep past its limit, a sleep of a second that completes, a program
//!   that is not there. The laptop runs them; the host alone is told how
//!   each ended, as a process would tell it. A Worker runs no command
//!   (decision 0045, `STOL-worker-requests`): a case that needs one
//!   ([`Case::needs_command`]) is not the Worker's, and the Worker runs
//!   every other over [`WITHOUT_COMMANDS`] ([`without_commands`]), and is
//!   refused [`WEAVE`]. A place that runs commands
//!   ends them when they end, at any time after they start: so no case asks
//!   anything between a command's start and the [`Step::End`] after it,
//!   but of the one that takes a second (`lingers`), which is patched or
//!   deleted while it runs.
//! - **Time.** The host alone and the Worker are handed a clock that
//!   moves only when a case lets time pass; the laptop's is real. A wait
//!   ([`WAIT`]) is short, and the time let pass after it is long.
//! - **The store failing.** A write that fails is a step's one write
//!   ([`Keep::one_write`](stol_host::keep::Keep::one_write)) that keeps
//!   nothing: a [`Flaky`] store in memory on the host alone and on the
//!   laptop, a transaction rolled back on the Worker.
//!
//! **What is compared** is what the contract fixes, with what only a clock
//! or a place decides taken out ([`Reply::read`], [`said`]): each reply's
//! status, the kind of its body, its `Allow` and `WWW-Authenticate`, and
//! its body, with the time a record entered its state, the time of each
//! entry in its log, the manifest's `id` and `endpoint`, and an error's
//! words after their first colon taken out; each event's type, subject and
//! data, without its duration, and the words of an ending after their
//! first colon (each place says why in its own words); the count in each
//! event's ID; where each record ends.
//!
//! **A case two places answer differently** is not smoothed over: the case
//! stays, a row in `quality/findings.md` says what differs, and the place
//! that differs runs it ignored, the reason naming the finding.

// Each place uses its own part of this.
#![allow(dead_code)]

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use stol_engine::{Engine, Held, MemoryStore, Stepped, Store};
use stol_host::Served;
use stol_host::keep::{self, Keep, Work};

/// The stol's name, which each event's `source` says.
pub const NAME: &str = "contract";

/// Where a place is reached when it is not reached at all: the Worker's
/// endpoint, which names its stol ([`NAME`]).
pub const ENDPOINT: &str = "https://contract.example";

/// The time a place's clock starts at when a case hands it the time, in
/// Unix milliseconds.
pub const T0: u64 = 1_800_000_000_000;

/// The token of a case that has one.
pub const TOKEN: &str = "s3cret";

/// How long a record waits in `waiting` before it moves on, in
/// milliseconds: the state's `after`.
pub const WAIT: u64 = 1_000;

/// The program a state's command names that is not there: it is never
/// started.
pub const ABSENT: &str = "/no/such/program";

/// The weave every case is run over, as its JSON document. A record posted
/// with no state is held in `inbox`, and stays. One sent to a state with a
/// command runs that command, and goes to `done` when it completed and to
/// `failed` when it failed; from `doomed` a failed command has nowhere to
/// go. One sent to `waiting` goes to `done` once [`WAIT`] has passed; one
/// sent to `asking` goes to `done` once it has an `answer`.
pub const WEAVE: &str = r#"{
  "weavecode": 0.1,
  "start": "inbox",
  "state": {
    "inbox": {},
    "completes": { "run": "completes", "move": [{ "completed": "done" }, { "failed": "failed" }] },
    "fails": { "run": "fails", "move": [{ "completed": "done" }, { "failed": "failed" }] },
    "outlives": { "run": "outlives", "move": [{ "completed": "done" }, { "failed": "failed" }] },
    "absent": { "run": ["/no/such/program"], "move": [{ "completed": "done" }, { "failed": "failed" }] },
    "doomed": { "run": "fails", "move": [{ "completed": "done" }] },
    "lingers": { "run": "lingers", "move": [{ "completed": "done" }] },
    "waiting": { "move": [{ "after": "1s", "go": "done" }] },
    "asking": { "move": [{ "when": { "ne": ["answer", null] }, "go": "done" }] },
    "done": {},
    "failed": {}
  }
}"#;

/// [`WEAVE`] without the states that have a command: what a place that
/// runs no command, a Worker, runs the cases that need none over.
pub const WITHOUT_COMMANDS: &str = r#"{
  "weavecode": 0.1,
  "start": "inbox",
  "state": {
    "inbox": {},
    "waiting": { "move": [{ "after": "1s", "go": "done" }] },
    "asking": { "move": [{ "when": { "ne": ["answer", null] }, "go": "done" }] },
    "done": {},
    "failed": {}
  }
}"#;

/// How a command comes to its end, as the process that runs it would say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    /// It exits with this status, having written this to its stderr and
    /// nothing to its stdout.
    Exits(i32, &'static str),
    /// It is still running when its limit passes.
    PastLimit,
    /// It is never started: its program is not there.
    NeverStarts,
}

/// One leaf of the threading: its name, which the weave's line is, the
/// command it runs, its limit as a threading writes it, and how it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf {
    /// The name the weave writes.
    pub name: &'static str,
    /// The command line, run with `sh -c`.
    pub command: &'static str,
    /// Its limit, as a threading writes it.
    pub limit: &'static str,
    /// How it ends.
    pub ends: Ends,
}

/// The threading's leaves. The program [`ABSENT`] is none of them: the
/// weave writes it as a list, which no leaf names.
pub const LEAVES: [Leaf; 4] = [
    Leaf {
        name: "completes",
        command: "true",
        limit: "1m",
        ends: Ends::Exits(0, ""),
    },
    Leaf {
        name: "fails",
        command: "echo oops >&2; exit 3",
        limit: "1m",
        ends: Ends::Exits(3, "oops\n"),
    },
    Leaf {
        name: "outlives",
        command: "sleep 5",
        limit: "100ms",
        ends: Ends::PastLimit,
    },
    Leaf {
        name: "lingers",
        command: "sleep 1",
        limit: "1m",
        ends: Ends::Exits(0, ""),
    },
];

/// The leaf a line names: by its name, as the weave writes it, or by its
/// command, as a place finds it; `None` for any other line.
#[must_use]
pub fn leaf(line: &str) -> Option<&'static Leaf> {
    LEAVES
        .iter()
        .find(|leaf| leaf.name == line || leaf.command == line)
}

/// How a command a place was told to start ends: as its leaf says, and
/// never started when it is [`ABSENT`], or any line no leaf names.
#[must_use]
pub fn ends(line: &str) -> Ends {
    leaf(line).map_or(Ends::NeverStarts, |leaf| leaf.ends)
}

/// The threading every place is handed, as its JSON document: the leaves,
/// and nothing else. Each place adds the one adapter it hears events with.
#[must_use]
pub fn threading() -> Value {
    let leaves: serde_json::Map<String, Value> = LEAVES
        .iter()
        .map(|leaf| {
            let written = json!({ "command": leaf.command, "limit": leaf.limit });
            (leaf.name.to_string(), written)
        })
        .collect();
    json!({ "leaves": leaves })
}

/// A request to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// Its method.
    pub method: &'static str,
    /// Its path, and its query when it has one.
    pub target: String,
    /// Its `Content-Type`.
    pub content_type: Option<&'static str>,
    /// Its `Idempotency-Key`, as it is sent.
    pub key: Option<String>,
    /// Its `Authorization`.
    pub authorization: Option<String>,
    /// Its body.
    pub body: Vec<u8>,
}

impl Asked {
    /// A request with no body.
    #[must_use]
    pub fn new(method: &'static str, target: &str) -> Self {
        Self {
            method,
            target: target.to_string(),
            content_type: None,
            key: None,
            authorization: None,
            body: Vec::new(),
        }
    }

    /// `GET target`.
    #[must_use]
    pub fn get(target: &str) -> Self {
        Self::new("GET", target)
    }

    /// `POST /records` of `{"id": id}`, as JSON, with `id` as its
    /// `Idempotency-Key`, sent to `state` when it is some.
    #[must_use]
    pub fn post(id: &str, state: Option<&str>) -> Self {
        let target = state.map_or_else(
            || "/records".to_string(),
            |state| format!("/records?state={state}"),
        );
        Self {
            content_type: Some("application/json"),
            key: Some(format!("\"{id}\"")),
            body: json!({ "id": id }).to_string().into_bytes(),
            ..Self::new("POST", &target)
        }
    }

    /// `PATCH /records/{id}` of `patch`, as JSON.
    #[must_use]
    pub fn patch(id: &str, patch: &str) -> Self {
        Self::new("PATCH", &format!("/records/{id}"))
            .typed("application/json")
            .body(patch)
    }

    /// `DELETE /records/{id}`.
    #[must_use]
    pub fn delete(id: &str) -> Self {
        Self::new("DELETE", &format!("/records/{id}"))
    }

    /// The same request, its body `body`.
    #[must_use]
    pub fn body(mut self, body: &str) -> Self {
        self.body = body.as_bytes().to_vec();
        self
    }

    /// The same request, its `Content-Type` `content_type`.
    #[must_use]
    pub const fn typed(mut self, content_type: &'static str) -> Self {
        self.content_type = Some(content_type);
        self
    }

    /// The same request, carrying the token [`TOKEN`].
    #[must_use]
    pub fn bearer(mut self) -> Self {
        self.authorization = Some(format!("Bearer {TOKEN}"));
        self
    }
}

/// A reply as a place sent it: everything the contract compares, and more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sent {
    /// The status.
    pub status: u16,
    /// The `Content-Type`.
    pub content_type: Option<String>,
    /// The `Allow`.
    pub allow: Option<String>,
    /// The `WWW-Authenticate`.
    pub challenge: Option<String>,
    /// The body.
    pub body: Vec<u8>,
}

/// A reply as the contract compares it ([`Reply::read`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// The status.
    pub status: u16,
    /// The kind of the body: its `Content-Type` without its parameters.
    pub content_type: Option<String>,
    /// The `Allow`.
    pub allow: Option<String>,
    /// The `WWW-Authenticate`.
    pub challenge: Option<String>,
    /// The body: JSON as JSON, with what only a clock or a place decides
    /// taken out; text up to its first colon; nothing as `null`.
    pub body: Value,
}

impl Reply {
    /// `sent`, the reply to a request for `target`, as the contract
    /// compares it.
    #[must_use]
    pub fn read(sent: &Sent, target: &str) -> Self {
        let content_type = sent
            .content_type
            .as_deref()
            .and_then(|value| value.split(';').next())
            .map(|kind| kind.trim().to_string());
        let body = if sent.body.is_empty() {
            Value::Null
        } else {
            match serde_json::from_slice::<Value>(&sent.body) {
                Ok(mut value) => {
                    if target == "/.well-known/stol.json"
                        && let Some(manifest) = value.as_object_mut()
                    {
                        manifest.remove("id");
                        manifest.remove("endpoint");
                    }
                    timeless(&mut value);
                    value
                }
                Err(_) => Value::String(first_words(&String::from_utf8_lossy(&sent.body))),
            }
        };
        Self {
            status: sent.status,
            content_type,
            allow: sent.allow.clone(),
            challenge: sent.challenge.clone(),
            body,
        }
    }

    /// A reply of `status` with JSON `body`.
    #[must_use]
    pub fn json(status: u16, body: Value) -> Self {
        Self {
            status,
            content_type: Some("application/json".to_string()),
            allow: None,
            challenge: None,
            body,
        }
    }

    /// A reply of `status` with a line of text, up to its first colon.
    #[must_use]
    pub fn text(status: u16, words: &str) -> Self {
        Self {
            content_type: Some("text/plain".to_string()),
            body: Value::String(words.to_string()),
            ..Self::json(status, Value::Null)
        }
    }

    /// A reply of `status` with no body.
    #[must_use]
    pub fn empty(status: u16) -> Self {
        Self {
            content_type: None,
            ..Self::json(status, Value::Null)
        }
    }

    /// The same reply, saying `Allow: allow`.
    #[must_use]
    pub fn allow(mut self, allow: &str) -> Self {
        self.allow = Some(allow.to_string());
        self
    }

    /// The same reply, saying `WWW-Authenticate: challenge`.
    #[must_use]
    pub fn challenge(mut self, challenge: &str) -> Self {
        self.challenge = Some(challenge.to_string());
        self
    }

    /// The same reply, its body's kind `content_type`.
    #[must_use]
    pub fn typed(mut self, content_type: &str) -> Self {
        self.content_type = Some(content_type.to_string());
        self
    }
}

/// Words up to their first colon, trimmed: what a host chose to say,
/// without where, which may be a reader's or a store's own words.
fn first_words(words: &str) -> String {
    words
        .split(':')
        .next()
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// `value` with what only a clock decides taken out, wherever it is: the
/// time a record entered its state (`since`), the time of each entry in a
/// log (`at`), and a duration; and an error's words after their first
/// colon.
fn timeless(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for volatile in ["since", "at", "duration_ms"] {
                object.remove(volatile);
            }
            if let Some(Value::String(error)) = object.get_mut("error") {
                *error = first_words(error);
            }
            object.values_mut().for_each(timeless);
        }
        Value::Array(items) => items.iter_mut().for_each(timeless),
        _ => {}
    }
}

/// One step of a case.
// A case has a handful of steps, made once: their size costs nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Send this request; this must come back.
    Send(Asked, Reply),
    /// Let this many milliseconds pass: each timer due in them fires, and
    /// each ending said again in them is said.
    Pass(u64),
    /// Each command started and not yet ended ends, as its leaf says. A
    /// place that runs its commands waits here until `said` endings have
    /// been said since the case began.
    End {
        /// How many `ended` events have been said by now.
        said: usize,
    },
    /// Of the store's writes from now, the one after `after` more fails
    /// and keeps nothing.
    StoreFails {
        /// How many writes go through first.
        after: usize,
    },
}

/// One case of the contract.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// Its name, which cites what it holds, as each place's test is named.
    pub name: &'static str,
    /// The token the place is started with, when it has one.
    pub token: Option<&'static str>,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// Each event said, in order, as [`said`] reads it.
    pub events: Vec<Value>,
    /// Each command started, by its leaf's name, with the record it was
    /// handed; none that was never started.
    pub started: Vec<(String, Value)>,
    /// What `GET /records` says after, as [`Reply::read`] reads its body.
    pub held: Value,
    /// Whether a command is run as a program in it: a place that runs no
    /// command, a Worker, does not run it (decision 0045).
    pub needs_command: bool,
}

/// How a place takes a case's steps.
#[allow(async_fn_in_trait)]
pub trait Place {
    /// Send `asked`, and say what came back.
    async fn send(&mut self, asked: &Asked) -> Result<Sent, String>;
    /// Let `ms` milliseconds pass ([`Step::Pass`]).
    async fn pass(&mut self, ms: u64) -> Result<(), String>;
    /// End each command started and not ended ([`Step::End`]).
    async fn end(&mut self, said: usize) -> Result<(), String>;
    /// Fail the write after `after` more ([`Step::StoreFails`]).
    async fn store_fails(&mut self, after: usize) -> Result<(), String>;
    /// Each event said since the case began, as the CloudEvent the place
    /// was handed, in order. `expected` is how many the case expects: a
    /// place that hands events on off to one side may wait for them.
    async fn events(&mut self, expected: usize) -> Result<Vec<String>, String>;
    /// Each command started since the case began, by the name of its leaf
    /// ([`leaf`]), with the record it was handed; none that was never
    /// started.
    async fn started(&mut self) -> Result<Vec<(String, Value)>, String>;
}

/// An event as the contract compares it: its `type`, `subject` and `data`,
/// without `duration_ms`, and an ending's `message` up to its first colon.
/// Its ID must be the time of the place's first event and `n`, the event's
/// place among those said, its `source` the stol's name, its
/// `specversion` 1.0 and its `time` RFC 3339.
///
/// # Errors
///
/// What is wrong with `body` that the contract fixes.
pub fn said(body: &str, n: usize) -> Result<Value, String> {
    let event: Value = serde_json::from_str(body).map_err(|error| format!("{error}: {body}"))?;
    let id = event["id"].as_str().unwrap_or_default();
    let counted = id
        .split_once('-')
        .is_some_and(|(ms, count)| ms.parse::<u64>().is_ok() && count == n.to_string());
    let time = event["time"].as_str().unwrap_or_default();
    let rfc3339 = time.len() == 24 && time.ends_with('Z') && time.get(10..11) == Some("T");
    if !counted || event["source"] != NAME || event["specversion"] != "1.0" || !rfc3339 {
        return Err(format!("event {n} is not one the contract reads: {body}"));
    }
    let mut data = event["data"].clone();
    if let Some(data) = data.as_object_mut() {
        data.remove("duration_ms");
        if event["type"] == "stol.command.ended"
            && let Some(Value::String(message)) = data.get_mut("message")
        {
            *message = first_words(message);
        }
    }
    Ok(json!({ "type": event["type"], "subject": event["subject"], "data": data }))
}

/// An event as [`said`] reads it.
#[must_use]
pub fn event(kind: &str, subject: &str, data: Value) -> Value {
    json!({ "type": format!("stol.{kind}"), "subject": subject, "data": data })
}

/// A record as `GET /records` shows it, as [`Reply::read`] reads it.
#[must_use]
pub fn held(id: &str, state: &str, record: &str) -> Value {
    json!({ "id": id, "state": state, "record": { "id": record } })
}

/// Take each step of `case` on `place`, and say each way what came back
/// is not what the case says.
///
/// # Errors
///
/// Every difference, one to a line.
pub async fn run(place: &mut impl Place, case: &Case) -> Result<(), String> {
    let mut wrong = Vec::new();
    for (at, step) in case.steps.iter().enumerate() {
        match step {
            Step::Send(asked, expected) => {
                let sent = place.send(asked).await?;
                let got = Reply::read(&sent, &asked.target);
                if got != *expected {
                    wrong.push(format!(
                        "step {at}, {} {}: got {got:?}, not {expected:?}",
                        asked.method, asked.target
                    ));
                }
            }
            Step::Pass(ms) => place.pass(*ms).await?,
            Step::End { said } => place.end(*said).await?,
            Step::StoreFails { after } => place.store_fails(*after).await?,
        }
    }

    let bodies = place.events(case.events.len()).await.unwrap_or_else(|why| {
        wrong.push(why);
        Vec::new()
    });
    let events = bodies
        .iter()
        .enumerate()
        .map(|(n, body)| said(body, n))
        .collect::<Result<Vec<_>, _>>()?;
    if events != case.events {
        wrong.push(format!(
            "events: got {}, not {}",
            Value::from(events),
            Value::from(case.events.clone())
        ));
    }

    let started = place.started().await?;
    if started != case.started {
        wrong.push(format!(
            "commands started: got {started:?}, not {:?}",
            case.started
        ));
    }

    let mut asked = Asked::get("/records");
    if case.token.is_some() {
        asked = asked.bearer();
    }
    let sent = place.send(&asked).await?;
    let held = Reply::read(&sent, "/records");
    if held != Reply::json(200, case.held.clone()) {
        wrong.push(format!(
            "GET /records after: got {held:?}, not {}",
            case.held
        ));
    }

    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{}:\n{}", case.name, wrong.join("\n")))
    }
}

/// Every case, by its name: each place runs each of these.
#[must_use]
pub fn cases() -> Vec<Case> {
    vec![
        a_post_is_held(),
        a_post_refused(),
        the_same_key_posted_twice(),
        a_post_with_no_token(WEAVE),
        each_refusal_route_gives(),
        a_post_past_two_mebibytes(),
        a_command_that_completes(),
        a_command_that_fails(),
        a_command_past_its_limit(),
        a_command_that_never_starts(),
        a_record_gone(),
        a_wait_that_ends(),
        a_wake_the_store_could_not_keep(),
        an_ending_the_store_could_not_keep(),
        a_never_started_ending_the_store_could_not_keep(),
        a_refused_post_the_store_could_not_keep(),
        records_listed_and_filtered(WEAVE),
        a_patch_that_opens_a_way_out(),
        a_patch_while_a_command_runs(),
        a_record_deleted(),
        a_delete_while_a_command_runs(),
    ]
}

/// The case named `name`.
///
/// # Errors
///
/// There is none.
pub fn case(name: &str) -> Result<Case, String> {
    cases()
        .into_iter()
        .find(|case| case.name == name)
        .ok_or_else(|| format!("the contract has no case {name}"))
}

/// Every case that needs no command run as a program, for a place that runs
/// none, a Worker, over [`WITHOUT_COMMANDS`]: what `GET /health` says
/// names that weave.
#[must_use]
pub fn without_commands() -> Vec<Case> {
    cases()
        .into_iter()
        .filter(|case| !case.needs_command)
        .map(|case| {
            if case.token.is_some() {
                a_post_with_no_token(WITHOUT_COMMANDS)
            } else if case.name == "stol_http_held_records_listed_and_filtered" {
                records_listed_and_filtered(WITHOUT_COMMANDS)
            } else {
                case
            }
        })
        .collect()
}

/// The name of every case.
#[must_use]
pub fn names() -> Vec<&'static str> {
    cases().iter().map(|case| case.name).collect()
}

/// A case with no token, no command started, and these steps, events and
/// records held after.
fn plain(name: &'static str, steps: Vec<Step>, events: Vec<Value>, held: Value) -> Case {
    Case {
        name,
        token: None,
        steps,
        events,
        started: Vec::new(),
        held,
        needs_command: false,
    }
}

/// `{"id": id}`, the reply to a post held under `id`.
fn id(id: &str) -> Value {
    json!({ "id": id })
}

fn posted(subject: &str, to: &str) -> Value {
    event(
        "record.posted",
        subject,
        json!({ "to": to, "reason": "Posted" }),
    )
}

fn moved(subject: &str, from: &str, to: &str, reason: &str) -> Value {
    event(
        "record.moved",
        subject,
        json!({ "from": from, "to": to, "reason": reason }),
    )
}

fn started(subject: &str, from: &str, command: &str) -> Value {
    event(
        "command.started",
        subject,
        json!({ "from": from, "command": command }),
    )
}

fn refused(subject: &str, message: &str) -> Value {
    event(
        "record.refused",
        subject,
        json!({ "reason": "Refused", "message": message }),
    )
}

/// The refusal of a post to `nowhere`, a state the stol has not.
const NOWHERE: &str = "\"nowhere\" is not a state the stol has";

/// **`STOL-arrival`** / **`STOL-start`.** A post is held at the start,
/// under the ID the store hands out, and is served with its log.
fn a_post_is_held() -> Case {
    plain(
        "stol_arrival_a_post_is_held",
        vec![
            Step::Send(Asked::post("r1", None), Reply::json(201, id("1"))),
            Step::Send(
                Asked::get("/records/1"),
                Reply::json(
                    200,
                    json!({
                        "id": "1",
                        "state": "inbox",
                        "record": { "id": "r1" },
                        "log": [{ "to": "inbox", "reason": "Posted" }]
                    }),
                ),
            ),
        ],
        vec![posted("1", "inbox")],
        json!([held("1", "inbox", "r1")]),
    )
}

/// **`STOL-side-channel`** / **`STOL-arrival`.** A post sent to a state the
/// stol has not is refused, nothing is held for it, and it is said
/// `refused`, by the key its sender gave it; one with no key, by nothing.
/// A key that is not a Structured Field String is refused before any of
/// it is read, and nothing is said.
fn a_post_refused() -> Case {
    let mut unkeyed = Asked::post("r2", Some("nowhere"));
    unkeyed.key = None;
    let mut misshapen = Asked::post("r3", None);
    misshapen.key = Some("r3".to_string());
    plain(
        "stol_side_channel_a_post_refused",
        vec![
            Step::Send(
                Asked::post("r1", Some("nowhere")),
                Reply::json(422, json!({ "error": NOWHERE })),
            ),
            Step::Send(unkeyed, Reply::json(422, json!({ "error": NOWHERE }))),
            Step::Send(
                misshapen,
                Reply::json(
                    400,
                    json!({ "error": "Idempotency-Key is a string in double quotes, as Idempotency-Key" }),
                ),
            ),
        ],
        vec![refused("r1", NOWHERE), refused("", NOWHERE)],
        json!([]),
    )
}

/// **`STOL-http-submit`** / decision 0035, point 4. A post's body past two
/// mebibytes is refused 413 in every place, before any of it is read as
/// JSON: nothing is stepped, held or said (finding 129). The limit and the
/// reply are the host's (`stol_host::request::BODY_LIMIT`).
fn a_post_past_two_mebibytes() -> Case {
    let pad = "x".repeat(2 * 1024 * 1024 + 1024);
    let body = json!({ "id": "big", "pad": pad }).to_string();
    plain(
        "stol_http_submit_a_post_past_two_mebibytes",
        vec![Step::Send(
            Asked::post("big", Some("nowhere")).body(&body),
            Reply::text(413, "Failed to buffer the request body"),
        )],
        Vec::new(),
        json!([]),
    )
}

/// **`STOL-arrival`** (R16). The same `Idempotency-Key` posted twice is one
/// record, said once; another key is another record.
fn the_same_key_posted_twice() -> Case {
    plain(
        "stol_arrival_the_same_key_posted_twice",
        vec![
            Step::Send(Asked::post("r1", None), Reply::json(201, id("1"))),
            Step::Send(Asked::post("r1", None), Reply::json(201, id("1"))),
            Step::Send(Asked::post("r2", None), Reply::json(201, id("2"))),
        ],
        vec![posted("1", "inbox"), posted("2", "inbox")],
        json!([held("1", "inbox", "r1"), held("2", "inbox", "r2")]),
    )
}

/// **Decision 0025, point 9.** With a token, a request that does not carry
/// it, or carries another, is 401 with `WWW-Authenticate: Bearer`, and
/// nothing is done; `GET /health` is served to anyone; one that carries it
/// is served, its scheme read in any case. `GET /health` names `weave`.
fn a_post_with_no_token(weave: &str) -> Case {
    let refused = Reply::empty(401).challenge("Bearer");
    let mut wrong = Asked::post("r1", None);
    wrong.authorization = Some("Bearer not-the-token".to_string());
    let mut lower = Asked::post("r3", None);
    lower.authorization = Some(format!("bearer {TOKEN}"));
    Case {
        token: Some(TOKEN),
        ..plain(
            "decision_0025_a_post_with_no_token",
            vec![
                Step::Send(Asked::post("r1", None), refused.clone()),
                Step::Send(Asked::get("/records"), refused.clone()),
                Step::Send(wrong, refused),
                Step::Send(
                    Asked::get("/health"),
                    Reply::json(200, health(weave)).typed("application/health+json"),
                ),
                Step::Send(Asked::post("r2", None).bearer(), Reply::json(201, id("1"))),
                Step::Send(lower, Reply::json(201, id("2"))),
            ],
            vec![posted("1", "inbox"), posted("2", "inbox")],
            json!([held("1", "inbox", "r2"), held("2", "inbox", "r3")]),
        )
    }
}

/// What `GET /health` says of the stol `weave` makes: that it runs,
/// what build of stol runs it, and the weave's name and SHA-256.
fn health(weave: &str) -> Value {
    let weave = stol_host::serve::WeaveId::of(NAME, weave.as_bytes());
    stol_host::serve::Reply::health(&weave).body
}

/// **`STOL-http-submit`** / **`STOL-no-produce`** / decision 0035, point
/// 4. Each refusal `route` gives, the same in every place: 404 for a path
/// not served, `/held` among them (decision 0044), 405 with what is allowed, 415 for a body that is not said to
/// be JSON, 400 for one that is not JSON and for a record ID that is not
/// UTF-8; and 404 for a record not held. Nothing is held and nothing said.
fn each_refusal_route_gives() -> Case {
    plain(
        "stol_http_each_refusal_route_gives",
        vec![
            Step::Send(Asked::get("/nowhere"), Reply::empty(404)),
            Step::Send(Asked::get("/held"), Reply::empty(404)),
            Step::Send(
                Asked::new("DELETE", "/records"),
                Reply::empty(405).allow("GET,HEAD,POST"),
            ),
            Step::Send(
                Asked::new("PUT", "/records/1"),
                Reply::empty(405).allow("GET,HEAD,PATCH,DELETE"),
            ),
            Step::Send(
                Asked::new("POST", "/weave"),
                Reply::empty(405).allow("GET,HEAD"),
            ),
            Step::Send(
                Asked::patch("1", "{}").typed("text/plain"),
                Reply::text(415, "Expected request with `Content-Type"),
            ),
            Step::Send(
                Asked::patch("1", "[]"),
                Reply::json(
                    400,
                    json!({ "error": "the body is the patch, and a patch is a JSON object, not an array" }),
                ),
            ),
            Step::Send(
                Asked::patch("9", "{}"),
                Reply::json(404, json!({ "error": "no record is held under \"9\"" })),
            ),
            Step::Send(
                Asked::delete("9"),
                Reply::json(404, json!({ "error": "no record is held under \"9\"" })),
            ),
            Step::Send(
                Asked::post("r1", None).typed("text/plain"),
                Reply::text(415, "Expected request with `Content-Type"),
            ),
            Step::Send(
                Asked::post("r1", None).body("{"),
                Reply::text(400, "Failed to parse the request body as JSON"),
            ),
            Step::Send(
                Asked::get("/records/%FF"),
                Reply::text(400, "Failed to read the record ID in the path"),
            ),
            Step::Send(
                Asked::get("/records/9"),
                Reply::json(404, json!({ "error": "no record is held under \"9\"" })),
            ),
        ],
        Vec::new(),
        json!([]),
    )
}

/// A case of one record, `c1`, sent to `state`, whose command ends as its
/// leaf `leaf` says; it is said ended with `ending`, then these
/// `after` events, and is held as `held` after.
fn commanded(
    name: &'static str,
    state: &str,
    command: &str,
    ran: Option<&str>,
    ending: Value,
    after: Vec<Value>,
    held: Value,
) -> Case {
    let mut events = vec![
        posted("1", state),
        started("1", state, command),
        event("command.ended", "1", ending),
    ];
    events.extend(after);
    Case {
        name,
        token: None,
        steps: vec![
            Step::Send(Asked::post("c1", Some(state)), Reply::json(201, id("1"))),
            Step::End { said: 1 },
        ],
        events,
        started: ran
            .map(|leaf| (leaf.to_string(), json!({ "id": "c1" })))
            .into_iter()
            .collect(),
        held,
        needs_command: true,
    }
}

/// **`STOL-exit`** / **`STOL-verb`.** A command that exits 0 takes its
/// completed way out; it is said started, ended with its exit, and moved.
fn a_command_that_completes() -> Case {
    commanded(
        "stol_exit_a_command_that_completes",
        "completes",
        "completes",
        Some("completes"),
        json!({ "from": "completes", "command": "completes", "exit": 0, "stderr": "" }),
        vec![moved("1", "completes", "done", "Completed")],
        json!([held("1", "done", "c1")]),
    )
}

/// **`STOL-exit`.** A command that exits 3 takes its failed way out, and
/// the end of its stderr is said.
fn a_command_that_fails() -> Case {
    commanded(
        "stol_exit_a_command_that_fails",
        "fails",
        "fails",
        Some("fails"),
        json!({ "from": "fails", "command": "fails", "exit": 3, "stderr": "oops" }),
        vec![moved("1", "fails", "failed", "Failed")],
        json!([held("1", "failed", "c1")]),
    )
}

/// **`STOL-exit`** / **`STOL-timeout`.** A command still running at its
/// limit has no exit: it takes its failed way out, said `TimedOut`.
fn a_command_past_its_limit() -> Case {
    commanded(
        "stol_exit_a_command_past_its_limit",
        "outlives",
        "outlives",
        Some("outlives"),
        json!({
            "from": "outlives",
            "command": "outlives",
            "reason": "TimedOut",
            "message": "the command ran out of time"
        }),
        vec![moved("1", "outlives", "failed", "TimedOut")],
        json!([held("1", "failed", "c1")]),
    )
}

/// **`STOL-exit`** / **`STOL-command`.** A command whose program is not
/// there is never started: it has no exit, and takes its failed way out.
fn a_command_that_never_starts() -> Case {
    commanded(
        "stol_exit_a_command_that_never_starts",
        "absent",
        ABSENT,
        None,
        json!({
            "from": "absent",
            "command": ABSENT,
            "message": "the command could not be started"
        }),
        vec![moved("1", "absent", "failed", "Failed")],
        json!([held("1", "failed", "c1")]),
    )
}

/// **`STOL-gone`** / **`STOL-arrival`.** A command that failed in a state
/// with only a completed way out leaves its record nowhere to go: it is
/// said gone, is served no longer, and its key still names the ID it was
/// held under.
fn a_record_gone() -> Case {
    let mut case = commanded(
        "stol_gone_a_record_with_nowhere_to_go",
        "doomed",
        "fails",
        Some("fails"),
        json!({ "from": "doomed", "command": "fails", "exit": 3, "stderr": "oops" }),
        vec![event(
            "record.gone",
            "1",
            json!({ "from": "doomed", "reason": "Gone" }),
        )],
        json!([]),
    );
    case.steps.extend([
        Step::Send(
            Asked::get("/records/1"),
            Reply::json(404, json!({ "error": "no record is held under \"1\"" })),
        ),
        Step::Send(Asked::post("c1", Some("doomed")), Reply::json(201, id("1"))),
    ]);
    case
}

/// **`STOL-timeout`** / **`STOL-host`.** A record in a state with an
/// `after` stays until its time comes, and then moves, with nothing
/// arriving: the place is woken.
fn a_wait_that_ends() -> Case {
    plain(
        "stol_timeout_a_wait_that_ends",
        vec![
            Step::Send(
                Asked::post("w1", Some("waiting")),
                Reply::json(201, id("1")),
            ),
            Step::Send(
                Asked::get("/records"),
                Reply::json(200, json!([held("1", "waiting", "w1")])),
            ),
            Step::Pass(WAIT * 3),
        ],
        vec![
            posted("1", "waiting"),
            moved("1", "waiting", "done", "After"),
        ],
        json!([held("1", "done", "w1")]),
    )
}

/// **`STOL-timeout`** / **`STOL-host`.** A wake whose step the store could
/// not keep keeps nothing, and the place is woken again a second later:
/// the record moves then.
fn a_wake_the_store_could_not_keep() -> Case {
    let mut case = a_wait_that_ends();
    case.name = "stol_timeout_a_wake_the_store_could_not_keep";
    case.steps.insert(2, Step::StoreFails { after: 0 });
    case.steps.push(Step::Pass(2_000));
    case
}

/// **`STOL-exit`** / decision 0035, "Where the two hosts differ". An
/// ending the store could not keep is not lost: the place says it again a
/// second later, the record moves by it, and it is said ended once.
fn an_ending_the_store_could_not_keep() -> Case {
    let mut case = commanded(
        "decision_0035_an_ending_the_store_could_not_keep",
        "completes",
        "completes",
        Some("completes"),
        json!({ "from": "completes", "command": "completes", "exit": 0, "stderr": "" }),
        vec![moved("1", "completes", "done", "Completed")],
        json!([held("1", "done", "c1")]),
    );
    case.steps.insert(0, Step::StoreFails { after: 1 });
    case.steps.push(Step::Pass(1_500));
    case
}

/// **`STOL-exit`** / decision 0035, "Where the two hosts differ". The
/// ending of a command that was never started is an ending like any other:
/// when the store could not keep it, the place says it again a second
/// later, and the record moves by it.
fn a_never_started_ending_the_store_could_not_keep() -> Case {
    let mut case = commanded(
        "decision_0035_a_never_started_ending_the_store_could_not_keep",
        "absent",
        ABSENT,
        None,
        json!({
            "from": "absent",
            "command": ABSENT,
            "message": "the command could not be started"
        }),
        vec![moved("1", "absent", "failed", "Failed")],
        json!([held("1", "failed", "c1")]),
    );
    case.steps.insert(0, Step::StoreFails { after: 1 });
    case.steps.push(Step::Pass(1_500));
    case
}

/// Decision 0035, "Where the two hosts differ". A post refused when the
/// store also fails to keep its step is said `refused` all the same; the
/// reply is the store's error.
fn a_refused_post_the_store_could_not_keep() -> Case {
    plain(
        "decision_0035_a_refused_post_the_store_could_not_keep",
        vec![
            Step::StoreFails { after: 0 },
            Step::Send(
                Asked::post("r1", Some("nowhere")),
                Reply::json(500, json!({ "error": "record store" })),
            ),
        ],
        vec![refused("r1", NOWHERE)],
        json!([]),
    )
}

/// **`STOL-http-held`** / decision 0044. `GET /records` is every record
/// held; with `?state=`, those in that state, and a state the weave has not
/// is refused as a post sent to it is, and said by no event. `/held` is
/// not served. `GET /weave` is the weave, `weave`, as JSON.
fn records_listed_and_filtered(weave: &str) -> Case {
    let weave: Value = serde_json::from_str(weave).unwrap_or_default();
    plain(
        "stol_http_held_records_listed_and_filtered",
        vec![
            Step::Send(Asked::post("r1", None), Reply::json(201, id("1"))),
            Step::Send(Asked::post("d1", Some("done")), Reply::json(201, id("2"))),
            Step::Send(
                Asked::get("/records"),
                Reply::json(
                    200,
                    json!([held("1", "inbox", "r1"), held("2", "done", "d1")]),
                ),
            ),
            Step::Send(
                Asked::get("/records?state=done"),
                Reply::json(200, json!([held("2", "done", "d1")])),
            ),
            Step::Send(
                Asked::get("/records?state=failed"),
                Reply::json(200, json!([])),
            ),
            Step::Send(
                Asked::get("/records?state=nowhere"),
                Reply::json(422, json!({ "error": NOWHERE })),
            ),
            Step::Send(Asked::get("/held"), Reply::empty(404)),
            Step::Send(Asked::get("/weave"), Reply::json(200, weave)),
        ],
        vec![posted("1", "inbox"), posted("2", "done")],
        json!([held("1", "inbox", "r1"), held("2", "done", "d1")]),
    )
}

/// **`STOL-patch`** / decision 0044. A record waits in a state with no
/// command; a patch that sets the field its way out reads moves it by
/// that way out, and the reply is the record after, the patch and the
/// move in its log.
fn a_patch_that_opens_a_way_out() -> Case {
    let patched = json!({ "id": "a1", "answer": 42 });
    plain(
        "stol_patch_a_patch_that_opens_a_way_out",
        vec![
            Step::Send(Asked::post("a1", Some("asking")), Reply::json(201, id("1"))),
            Step::Send(
                Asked::patch("1", r#"{"answer":42}"#),
                Reply::json(
                    200,
                    json!({
                        "id": "1",
                        "state": "done",
                        "record": patched,
                        "log": [
                            { "to": "asking", "reason": "Posted" },
                            { "to": "asking", "reason": "Patched" },
                            { "from": "asking", "to": "done", "reason": "When" }
                        ]
                    }),
                ),
            ),
        ],
        vec![posted("1", "asking"), moved("1", "asking", "done", "When")],
        json!([{ "id": "1", "state": "done", "record": patched }]),
    )
}

/// The events of one record, `l1`, sent to `lingers`, up to its command's
/// start.
fn lingering() -> Vec<Value> {
    vec![posted("1", "lingers"), started("1", "lingers", "lingers")]
}

/// **`STOL-patch`** / decision 0044. A patch of a record whose state's
/// command is running is refused, 409: the command was handed the record
/// as it was. The record is as it was, and moves when the command ends.
fn a_patch_while_a_command_runs() -> Case {
    let mut events = lingering();
    events.extend([
        event(
            "command.ended",
            "1",
            json!({ "from": "lingers", "command": "lingers", "exit": 0, "stderr": "" }),
        ),
        moved("1", "lingers", "done", "Completed"),
    ]);
    Case {
        name: "stol_patch_a_patch_while_a_command_runs",
        token: None,
        steps: vec![
            Step::Send(
                Asked::post("l1", Some("lingers")),
                Reply::json(201, id("1")),
            ),
            Step::Send(
                Asked::patch("1", r#"{"answer":42}"#),
                Reply::json(
                    409,
                    json!({ "error": "the command of \"lingers\" is running for record \"1\"" }),
                ),
            ),
            Step::End { said: 1 },
        ],
        events,
        started: vec![("lingers".to_string(), json!({ "id": "l1" }))],
        held: json!([held("1", "done", "l1")]),
        needs_command: true,
    }
}

/// **`STOL-delete`** / **`STOL-arrival`** / decision 0044. A record
/// deleted is no longer held: it is said gone, with the reason `Deleted`,
/// is served no longer, cannot be deleted again, and its key still names
/// the ID it was held under.
fn a_record_deleted() -> Case {
    let not_held = Reply::json(404, json!({ "error": "no record is held under \"1\"" }));
    plain(
        "stol_delete_a_record_deleted",
        vec![
            Step::Send(Asked::post("r1", None), Reply::json(201, id("1"))),
            Step::Send(Asked::delete("1"), Reply::empty(204)),
            Step::Send(Asked::get("/records/1"), not_held.clone()),
            Step::Send(Asked::delete("1"), not_held),
            Step::Send(Asked::post("r1", None), Reply::json(201, id("1"))),
        ],
        vec![
            posted("1", "inbox"),
            event(
                "record.gone",
                "1",
                json!({ "from": "inbox", "reason": "Deleted" }),
            ),
        ],
        json!([]),
    )
}

/// **`STOL-delete`** / decision 0044. A record deleted while its state's
/// command runs is gone at once. The command's ending afterwards, where a
/// place says one, moves nothing and is said by no event; a place that
/// can end the command ends it, and says none.
fn a_delete_while_a_command_runs() -> Case {
    let mut events = lingering();
    events.push(event(
        "record.gone",
        "1",
        json!({ "from": "lingers", "reason": "Deleted" }),
    ));
    Case {
        name: "stol_delete_a_delete_while_a_command_runs",
        token: None,
        steps: vec![
            Step::Send(
                Asked::post("l1", Some("lingers")),
                Reply::json(201, id("1")),
            ),
            // Long enough for a place that runs the command to have
            // started it, and short of its second.
            Step::Pass(300),
            Step::Send(Asked::delete("1"), Reply::empty(204)),
            Step::End { said: 0 },
            Step::Pass(1_500),
            Step::Send(
                Asked::get("/records/1"),
                Reply::json(404, json!({ "error": "no record is held under \"1\"" })),
            ),
        ],
        events,
        started: vec![("lingers".to_string(), json!({ "id": "l1" }))],
        held: json!([]),
        needs_command: true,
    }
}

/// Why a [`Flaky`] store failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broken;

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the write was told to fail")
    }
}

impl std::error::Error for Broken {}

/// Which write fails: one handle, shared by a test and its store.
#[derive(Debug, Clone, Default)]
pub struct Breaker(Arc<Mutex<Option<usize>>>);

impl Breaker {
    /// Of the writes from now, the one after `after` more fails.
    pub fn after(&self, after: usize) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(after);
    }

    /// Whether this write fails; counts it.
    #[must_use]
    pub fn fails(&self) -> bool {
        let mut left = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match *left {
            Some(0) => {
                *left = None;
                true
            }
            Some(more) => {
                *left = Some(more - 1);
                false
            }
            None => false,
        }
    }
}

/// A store in memory one of whose writes fails when its [`Breaker`] says:
/// that write ([`Keep::one_write`]) keeps nothing.
#[derive(Default)]
pub struct Flaky {
    kept: MemoryStore<Value>,
    breaker: Breaker,
}

impl Flaky {
    /// An empty store, its writes failing as `breaker` says.
    #[must_use]
    pub fn new(breaker: Breaker) -> Self {
        Self {
            kept: MemoryStore::new(),
            breaker,
        }
    }
}

impl Store<Value> for Flaky {
    type Error = Broken;

    fn id(&mut self) -> Result<String, Broken> {
        let Ok(id) = self.kept.id();
        Ok(id)
    }

    fn number(&mut self) -> Result<u64, Broken> {
        let Ok(number) = self.kept.number();
        Ok(number)
    }

    fn commanded(&self, number: u64) -> Result<Option<Held<Value>>, Broken> {
        let Ok(held) = self.kept.commanded(number);
        Ok(held)
    }

    fn due(&self, now: u64) -> Result<Vec<Held<Value>>, Broken> {
        let Ok(due) = self.kept.due(now);
        Ok(due)
    }

    fn save(&mut self, held: Held<Value>, wake: Option<u64>) -> Result<(), Broken> {
        let Ok(()) = self.kept.save(held, wake);
        Ok(())
    }

    fn forget(&mut self, id: &str) -> Result<(), Broken> {
        let Ok(()) = self.kept.forget(id);
        Ok(())
    }

    fn next_wake(&self) -> Result<Option<u64>, Broken> {
        let Ok(wake) = self.kept.next_wake();
        Ok(wake)
    }
}

impl Keep<Value> for Flaky {
    fn sent(&self, key: &str) -> Result<Option<String>, Broken> {
        Ok(self.kept.sent(key).map(str::to_string))
    }

    fn one_write<E>(
        engine: &mut Engine<Value, Self>,
        key: Option<&str>,
        work: impl Work<Value, Self, E>,
    ) -> Result<Result<Stepped, E>, Broken> {
        let store = engine.store_mut();
        let fails = store.breaker.fails();
        let before = store.kept.clone();
        let stepped = work(engine);
        let store = engine.store_mut();
        match &stepped {
            Ok(_) if fails => {
                store.kept = before;
                return Err(Broken);
            }
            Ok(done) => {
                if let Some((key, held)) = keep::kept(key, done) {
                    store.kept.keep_sent(key, held);
                }
            }
            Err(_) => store.kept = before,
        }
        Ok(stepped)
    }
}

impl Served<Value> for Flaky {
    fn every_held(&self) -> Result<Vec<Held<Value>>, Broken> {
        let Ok(held) = self.kept.every_held();
        Ok(held)
    }
}

/// A clock that moves only when a case lets time pass, for a place that
/// is handed the time: the time now, the time the host last asked to be
/// woken at, and each ending to say again, with when.
#[derive(Debug)]
pub struct Clock<T> {
    /// The time now, in Unix milliseconds.
    pub now: u64,
    armed: Option<u64>,
    again: Vec<(u64, T)>,
}

/// What is due when time passes on a [`Clock`].
#[derive(Debug, PartialEq, Eq)]
pub enum Due<T> {
    /// The time the host asked to be woken at came.
    Alarm,
    /// This ending is said again.
    Again(T),
}

impl<T> Default for Clock<T> {
    fn default() -> Self {
        Self {
            now: T0,
            armed: None,
            again: Vec::new(),
        }
    }
}

impl<T> Clock<T> {
    /// The host asked to be woken at `at`, when it is some: what a reply
    /// or an ending says, which only ever brings the time sooner.
    pub fn sooner(&mut self, at: Option<u64>) {
        if at.is_some() {
            self.armed = at;
        }
    }

    /// The host was woken, and asked to be woken next at `at`, or never.
    pub fn alarmed(&mut self, at: Option<u64>) {
        self.armed = at;
    }

    /// `ending` was not kept: it is said again a second from now, as each
    /// place does ([`RETRY_MS`](stol_host::threading::RETRY_MS)).
    pub fn again(&mut self, ending: T) {
        let at = self.now + stol_host::threading::RETRY_MS;
        self.again.push((at, ending));
    }

    /// What is due next by the time `until`, the clock moved to its time;
    /// none when nothing is, the clock moved to `until`.
    pub fn next(&mut self, until: u64) -> Option<Due<T>> {
        let again = self
            .again
            .iter()
            .enumerate()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(place, (at, _))| (place, *at));
        let alarm = self.armed.filter(|at| *at <= until);
        match (alarm, again.filter(|(_, at)| *at <= until)) {
            (Some(alarm), again) if again.is_none_or(|(_, at)| alarm <= at) => {
                self.now = self.now.max(alarm);
                self.armed = None;
                Some(Due::Alarm)
            }
            (_, Some((place, at))) => {
                self.now = self.now.max(at);
                Some(Due::Again(self.again.remove(place).1))
            }
            _ => {
                self.now = self.now.max(until);
                None
            }
        }
    }
}
