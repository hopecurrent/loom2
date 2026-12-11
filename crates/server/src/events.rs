//! The host says each event to its adapters (decision 0025, points 1 and
//! 2).
//!
//! A threading lists adapters ([`stoe_host::threading::Adapter`]). Each event
//! a step makes, and each command started and ended, is written as a
//! CloudEvent ([`stoe_engine::event`]) and handed to every adapter that
//! takes its type:
//!
//! - **a command** is run with `sh -c` in the directory the host runs in,
//!   the event, one line of JSON, on its stdin;
//! - **an address** is posted the event with
//!   `Content-Type: application/cloudevents+json` and the adapter's
//!   headers. An address read from a variable (decision 0031, point 2) is
//!   never said: a line on stderr names the variable in its place.
//!
//! Saying an event never blocks, delays or fails a step or a request: each
//! adapter has a queue of its own, [`QUEUE`] events long, drained in order
//! by a task of its own, and each send has a time limit, [`SEND_LIMIT`]. An
//! adapter that fails, is slow, hangs or is not there stops nothing and
//! moves no record: each failure, and each event dropped because its queue
//! is full, is one line on stderr. No event is kept: what is in a queue
//! when the sto stops is lost.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use stoe_engine::event::{CONTENT_TYPE, Event};
use stoe_engine::step::Ending;
use stoe_engine::{Arrival, Outcome, Stepped};
use stoe_host::threading::{Adapter as Written, AdapterTo};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::command::{self, Ran};
use crate::http::unix_ms;

/// How long one send may take: a command still running then is killed,
/// and a post not answered by then is given up.
pub const SEND_LIMIT: Duration = Duration::from_secs(10);

/// How many events wait for one adapter at most. An event said while its
/// adapter's queue is full is dropped, with one line on stderr.
pub const QUEUE: usize = 1024;

/// An adapter as the host sends to it: as the threading wrote it, with its
/// address and each header's value read. Its `Debug` names no header's
/// value, as one may be a secret, and no address read from a variable.
#[derive(Clone, PartialEq, Eq)]
pub struct Adapter {
    written: Written,
    url: Option<String>,
    headers: Vec<(String, String)>,
}

impl Adapter {
    /// `written`, its address and each header that names a variable read
    /// by `lookup`.
    ///
    /// # Errors
    ///
    /// The address or a header names a variable `lookup` finds no value
    /// in, said with the adapter it is in.
    pub fn settle(
        written: Written,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let said = |error: String| format!("adapter {}: {error}", written.label());
        let url = written.url(&lookup).map_err(said)?;
        let headers = written.headers(&lookup).map_err(said)?;
        Ok(Self {
            written,
            url,
            headers,
        })
    }
}

impl fmt::Debug for Adapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        formatter
            .debug_struct("Adapter")
            .field("to", &self.written.label())
            .field("events", &self.written.events)
            .field("headers", &names)
            .finish()
    }
}

/// One adapter's queue: the kinds it takes, and where its events wait.
struct Queue {
    written: Written,
    sender: mpsc::Sender<Arc<str>>,
}

/// Where a host says its events: one queue for each adapter.
pub struct Events {
    /// The weave's name: each event's `source`.
    source: String,
    /// When the host started, in Unix milliseconds, and its process: with
    /// [`Self::count`], each event's ID, unique within its source.
    began: String,
    count: AtomicU64,
    queues: Vec<Queue>,
}

impl Events {
    /// Say events of the weave called `source` to each of `adapters`, each
    /// drained by a task of its own until `stopped` says stop. Replies with
    /// the tasks, for the sto to wait for when it stops.
    pub fn start(
        source: &str,
        adapters: Vec<Adapter>,
        stopped: &watch::Receiver<()>,
    ) -> (Self, Vec<JoinHandle<()>>) {
        let mut queues = Vec::with_capacity(adapters.len());
        let mut tasks = Vec::with_capacity(adapters.len());
        for adapter in adapters {
            let (sender, receiver) = mpsc::channel(QUEUE);
            queues.push(Queue {
                written: adapter.written.clone(),
                sender,
            });
            tasks.push(tokio::spawn(drain(adapter, receiver, stopped.clone())));
        }
        let events = Self {
            source: source.to_string(),
            began: format!("{}-{}", unix_ms(), std::process::id()),
            count: AtomicU64::new(0),
            queues,
        };
        (events, tasks)
    }

    /// Hand `event` to each adapter that takes its type, at the time now.
    /// This never waits: an adapter whose queue is full is not handed it,
    /// and that is one line on stderr.
    pub fn say(&self, event: &Event) {
        let mut takers = self
            .queues
            .iter()
            .filter(|queue| queue.written.takes(event.kind))
            .peekable();
        if takers.peek().is_none() {
            return;
        }
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        let id = format!("{}-{number}", self.began);
        let json: Arc<str> = event.to_json(&self.source, &id, unix_ms()).into();
        for queue in takers {
            if let Err(mpsc::error::TrySendError::Full(_)) =
                queue.sender.try_send(Arc::clone(&json))
            {
                eprintln!(
                    "sto: adapter {}: its queue is full, and an event {} is dropped",
                    queue.written.label(),
                    event.kind.type_name()
                );
            }
        }
    }

    /// Say that a command ended: `told`, an event [`Event::ended`], with
    /// what applies of how it `ran`: its exit and the kept end of its
    /// stderr as `ending` keeps it for the record's log (the threading's
    /// `log_keep`), or why it has none. One the host killed at its limit
    /// ([`Ending::timed_out`]) says `TimedOut`.
    pub fn ended(&self, mut told: Event, ran: &Ran, ending: &Ending) {
        match &ran.exit {
            Ok(status) => {
                told.data.exit = ending.exit;
                told.data.stderr.clone_from(&ending.stderr);
                // Ended by a signal: no exit status, and the words say which.
                if status.code().is_none() {
                    told.data.message = Some(status.to_string());
                }
            }
            Err(why) => told.data.message = Some(why.clone()),
        }
        self.say(&if ending.timed_out {
            told.timed_out()
        } else {
            told
        });
    }

    /// Say what one step did: an event `posted` or `refused` for each of
    /// `arrivals`, by its outcome, then each move, then each record gone.
    ///
    /// An arrival placed with no state named was placed in `start`; one
    /// refused is called by `key`, the post's `Idempotency-Key`, or by
    /// nothing when it had none. A move says the reason the step says:
    /// `TimedOut` for a command the host killed at its time limit.
    pub fn stepped(&self, arrivals: &[Arrival], stepped: &Stepped, start: &str, key: Option<&str>) {
        let sender = key.unwrap_or_default();
        for (arrival, outcome) in arrivals.iter().zip(&stepped.outcomes) {
            let event = match outcome {
                Outcome::Accepted(id) => {
                    Event::posted(id, arrival.state.as_deref().unwrap_or(start))
                }
                Outcome::Refused { reason } => Event::refused(sender, reason),
                Outcome::Unreadable(unreadable) => Event::refused(sender, &unreadable.to_string()),
            };
            self.say(&event);
        }
        for moved in &stepped.moved {
            self.say(&Event::moved(moved));
        }
        for gone in &stepped.gone {
            self.say(&Event::gone(gone));
        }
    }
}

/// Where one adapter's events go, ready to send to.
enum Target {
    /// A command line, run with `sh -c`.
    Command(String),
    /// An address, posted to with these headers. `hidden` when it was
    /// read from a variable: no failure says it then.
    Post {
        client: reqwest::Client,
        url: String,
        headers: Vec<(String, String)>,
        hidden: bool,
    },
}

/// Send each event `receiver` is handed to `adapter`, in order, until it is
/// closed or `stopped` says stop. A send still running then is ended: a
/// command is killed.
async fn drain(
    adapter: Adapter,
    mut receiver: mpsc::Receiver<Arc<str>>,
    mut stopped: watch::Receiver<()>,
) {
    let name = adapter.written.label();
    let hidden = adapter.written.hides_its_address();
    let target = match (adapter.written.to, adapter.url) {
        (AdapterTo::Command(line), _) => Target::Command(line),
        // A settled adapter that posts has its address read: `settle` says so.
        (AdapterTo::Url { .. }, None) => return,
        (AdapterTo::Url { .. }, Some(url)) => {
            match reqwest::Client::builder().timeout(SEND_LIMIT).build() {
                Ok(client) => Target::Post {
                    client,
                    url,
                    headers: adapter.headers,
                    hidden,
                },
                // Only a system with no TLS roots to load comes here.
                Err(error) => {
                    eprintln!("sto: adapter {name}: no event can be posted: {error}");
                    return;
                }
            }
        }
    };
    loop {
        let sending = async {
            let event = receiver.recv().await?;
            Some(send(&target, &event).await)
        };
        let sent = tokio::select! {
            sent = sending => sent,
            _ = stopped.changed() => None,
        };
        match sent {
            None => break,
            Some(Ok(())) => {}
            Some(Err(why)) => eprintln!("sto: adapter {name}: an event was not sent: {why}"),
        }
    }
}

/// Send one event, `json`, to `target`; or why it was not sent.
async fn send(target: &Target, json: &str) -> Result<(), String> {
    match target {
        Target::Command(line) => {
            let ran = command::run_line(line, SEND_LIMIT, json.as_bytes().to_vec()).await;
            match &ran.exit {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => match ran.said() {
                    said if said.is_empty() => Err(status.to_string()),
                    said => Err(format!("{status}: {said}")),
                },
                Err(why) => Err(why.clone()),
            }
        }
        Target::Post {
            client,
            url,
            headers,
            hidden,
        } => {
            let mut request = client
                .post(url)
                .header(reqwest::header::CONTENT_TYPE, CONTENT_TYPE)
                .body(json.to_string());
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let response = request.send().await.map_err(|error| {
                if *hidden {
                    error.without_url().to_string()
                } else {
                    error.to_string()
                }
            })?;
            let status = response.status();
            if status.is_success() {
                return Ok(());
            }
            let body = response.text().await.unwrap_or_default();
            let said: String = body.trim().chars().take(200).collect();
            Err(format!("the address answered {status}: {said}"))
        }
    }
}
