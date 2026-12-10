//! A notification: a host tells its downstreams it has something new, and
//! a host that is told polls that upstream then.
//!
//! **`LOOM-host`.** A dev loom and a ci loom, started from the examples, on
//! random localhost ports. The
//! ci loom has the dev loom as its upstream; the tests say how it polls and
//! who notifies whom, post work to the dev loom, and watch the ci loom.

mod example;

use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::{Json, Router, routing::post};
use loom_core::Envelope;
use loom_engine::construct::Binding;
use loom_server::command::Leaves;
use loom_server::host;
use loom_server::http::{NOTIFY_PATH, RECORDS_PATH};
use loom_server::weave::{HostConfig, Poll, RunningLoom};
use serde_json::{Value, json};
use tokio::net::TcpListener;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How long a test waits between two looks, and how many times it looks.
const PAUSE: Duration = Duration::from_millis(5);
const TRIES: usize = 2_000;

/// Long enough for a host that was going to poll to have polled.
const SETTLE: Duration = Duration::from_millis(150);

fn config(poll: Poll, notify: &[&str]) -> HostConfig {
    HostConfig {
        poll,
        notify: notify.iter().map(ToString::to_string).collect(),
        leaves: Leaves::none(),
        folder: None,
        document: true,
    }
}

/// A dev loom that takes posted work items and posted results, and
/// notifies each of `notify`.
async fn dev(notify: &[&str]) -> Result<RunningLoom, Failure> {
    let posted = [
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "returned"),
    ];
    let hourly = Poll::Every(Duration::from_secs(3_600));
    let config = config(hourly, notify);
    Ok(host::start_at(
        &example::path("dev"),
        ("127.0.0.1", 0),
        None,
        &posted,
        config,
    )
    .await?)
}

/// A ci loom with the loom at `upstream` as its upstream.
async fn ci(upstream: &str, poll: Poll, notify: &[&str]) -> Result<RunningLoom, Failure> {
    let bound = [Binding::upstream(upstream, "candidate", "queued")];
    let config = config(poll, notify);
    Ok(host::start_at(&example::path("ci"), ("127.0.0.1", 0), None, &bound, config).await?)
}

fn envelope(id: &str, record_type: &str, depends_on: &[&str], record: Value) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 1_000,
        depends_on: depends_on.iter().map(ToString::to_string).collect(),
        record,
    }
}

/// Post the work item `id` to the dev loom at `dev`, and the result a
/// runner would send back for it: the dev loom then has a candidate.
async fn candidate_at(client: &reqwest::Client, dev: &str, id: &str) -> TestResult {
    let sent = [
        envelope(
            id,
            "work-item",
            &[],
            json!({ "id": id, "kind": "fix", "red_tests": [], "allowed_paths": [] }),
        ),
        envelope(
            &format!("{id}::result"),
            "work-result",
            &[id],
            json!({
                "id": id,
                "red_tests": [],
                "allowed_paths": [],
                "green_tests": [],
                "changed_files": [],
            }),
        ),
    ];
    for envelope in &sent {
        let posted = client
            .post(format!("{dev}{RECORDS_PATH}"))
            .json(envelope)
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201, "{}", posted.text().await?);
    }
    Ok(())
}

async fn admissions(client: &reqwest::Client, ci: &str) -> Result<Vec<Envelope>, Failure> {
    let url = format!("{ci}{RECORDS_PATH}/admission?since=0");
    Ok(client.get(url).send().await?.json().await?)
}

/// Look, [`PAUSE`] apart, until `found` says so.
async fn until<F: Future<Output = Result<bool, Failure>>>(
    what: &str,
    mut found: impl FnMut() -> F,
) -> TestResult {
    for _ in 0..TRIES {
        if found().await? {
            return Ok(());
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err(format!("never: {what}").into())
}

/// Send the loom at `to` a notification saying it is from `from`, and
/// reply with the status and the body it replied.
async fn notify(client: &reqwest::Client, to: &str, from: &str) -> Result<(u16, String), Failure> {
    let sent = client
        .post(format!("{to}{NOTIFY_PATH}"))
        .json(&json!({ "from": from }))
        .send()
        .await?;
    Ok((sent.status().as_u16(), sent.text().await?))
}

/// An address nothing listens at.
async fn nowhere() -> Result<String, Failure> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    Ok(format!("http://{}", listener.local_addr()?))
}

/// **`LOOM-host`.** A notification that is lost changes nothing but the
/// delay. The dev loom here notifies an address nothing listens at, so the
/// ci loom is never told; its regular poll, a short one, brings the
/// candidate all the same. Nothing is sent again, and the dev loom is none
/// the worse: it replies to the next post.
#[tokio::test]
async fn looms_host_lost_notification_only_delays_the_record() -> TestResult {
    let lost = nowhere().await?;
    let dev = dev(&[&lost]).await?;
    let fallback = Poll::Every(Duration::from_millis(20));
    let ci = ci(dev.base_url(), fallback, &[]).await?;
    let client = reqwest::Client::new();

    candidate_at(&client, dev.base_url(), "wi-lost").await?;

    until("the ci loom admits", || async {
        Ok(admissions(&client, ci.base_url()).await?.len() == 1)
    })
    .await?;
    candidate_at(&client, dev.base_url(), "wi-after").await?;
    until("the ci loom admits the second", || async {
        Ok(admissions(&client, ci.base_url()).await?.len() == 2)
    })
    .await?;
    Ok(())
}

/// **`LOOM-host`.** A host that is notified polls the upstream the
/// notification is from, and only when that address is one of its
/// upstreams. The ci loom here polls on no timer. A candidate waits at the
/// dev loom, which notifies nobody, and the ci loom does not ask. A
/// notification from a stranger, from the ci loom's own address, or with a
/// body that is none, is replied to as any is and polls nothing. One from
/// the dev loom's address is one poll, and the candidate is admitted.
#[tokio::test]
async fn looms_host_notification_from_a_stranger_polls_nothing() -> TestResult {
    let dev = dev(&[]).await?;
    let ci = ci(dev.base_url(), Poll::Off, &[]).await?;
    let client = reqwest::Client::new();
    candidate_at(&client, dev.base_url(), "wi-quiet").await?;

    tokio::time::sleep(SETTLE).await;
    assert_eq!(ci.polls(), 0);

    let stranger = notify(&client, ci.base_url(), "http://stranger.invalid").await?;
    let itself = notify(&client, ci.base_url(), ci.base_url()).await?;
    let unreadable = client
        .post(format!("{}{NOTIFY_PATH}", ci.base_url()))
        .body("{")
        .send()
        .await?;
    assert_eq!(unreadable.status().as_u16(), 204);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ci.polls(), 0);
    assert_eq!(admissions(&client, ci.base_url()).await?, []);

    // The upstream's address, written with a trailing slash or without.
    let upstream = notify(&client, ci.base_url(), &format!("{}/", dev.base_url())).await?;
    until("the ci loom admits", || async {
        Ok(admissions(&client, ci.base_url()).await?.len() == 1)
    })
    .await?;
    assert_eq!(ci.polls(), 1);

    // Every one was replied to alike: 204 and no body.
    assert_eq!(upstream, (204, String::new()));
    assert_eq!(stranger, upstream);
    assert_eq!(itself, upstream);

    // A loom with no upstream is notified to no purpose, and replies so.
    let alone = notify(&client, dev.base_url(), ci.base_url()).await?;
    assert_eq!(alone, upstream);
    assert_eq!(dev.polls(), 0);
    Ok(())
}

/// A stand-in downstream: it keeps the body of every notification it is
/// sent, and replies with 204.
async fn listening() -> Result<(String, Arc<Mutex<Vec<Value>>>), Failure> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&heard);
    let app = Router::new().route(
        NOTIFY_PATH,
        post(move |Json(body): Json<Value>| async move {
            keep.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(body);
            axum::http::StatusCode::NO_CONTENT
        }),
    );
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((address, heard))
}

/// **`LOOM-host`.** Many records produced in one step are one notification
/// to each downstream, and it carries no record: only the address of the
/// loom that has something new. Three candidates wait at the dev loom; the
/// ci loom is notified once, polls once, and admits all three in one step.
/// Its downstream hears from it once. A step that produces nothing, and a
/// poll that brings nothing, is no notification.
#[tokio::test]
async fn looms_host_one_step_is_one_notification_to_each_downstream() -> TestResult {
    let (downstream, heard) = listening().await?;
    let heard = || heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let dev = dev(&[]).await?;
    // The address is written with a trailing slash, and is reached.
    let told = format!("{downstream}/");
    let ci = ci(dev.base_url(), Poll::Off, &[&told]).await?;
    let client = reqwest::Client::new();
    for id in ["wi-a", "wi-b", "wi-c"] {
        candidate_at(&client, dev.base_url(), id).await?;
    }

    notify(&client, ci.base_url(), dev.base_url()).await?;
    until("the ci loom admits all three", || async {
        Ok(admissions(&client, ci.base_url()).await?.len() == 3)
    })
    .await?;
    until("the downstream is notified", || async {
        Ok(!heard().is_empty())
    })
    .await?;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(heard(), [json!({ "from": ci.base_url() })]);

    // Polled again, the dev loom has nothing new: no step, no notification.
    notify(&client, ci.base_url(), dev.base_url()).await?;
    until("the ci loom polls again", || async { Ok(ci.polls() == 2) }).await?;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(heard().len(), 1);
    Ok(())
}
