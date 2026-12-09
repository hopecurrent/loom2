//! Polling an upstream, with the fetch left to whoever has a network.
//!
//! Polling is the host's part (`LOOM-host`): the engine does no input or
//! output, and what a poll returns is handed to `step` as arrivals. A
//! Worker fetches with the Worker's `fetch`; [`Fetch`] is that one call, so
//! everything around it is plain Rust.
//!
//! `LOOM-weave-no-orchestrator`: a loom finds another by its manifest.
//! [`poll`] reads the manifest an upstream serves, then asks
//! `GET /records/{type}?since=` for each type its host binds for that
//! upstream that the manifest says the upstream produces
//! (`LOOM-envelope-poll`).
//!
//! `LOOM-weave-cycle`: an upstream that cannot be asked gives nothing and
//! keeps its cursor, so the next poll asks again from the same point, and a
//! loom may start before its upstream does.
//!
//! A notification goes the other way: [`notify`] tells each downstream that this loom
//! has something new, and carries no record ([`loom_engine::serve`]).

use std::future::Future;

use loom_core::{Envelope, LoomManifest};
use loom_engine::Arrival;
use loom_engine::serve::{self, MANIFEST_PATH, NOTIFY_PATH, RECORDS_PATH};
use serde::de::DeserializeOwned;

/// A way to `GET` a URL, and to `POST` JSON to one.
pub trait Fetch {
    /// The body the URL replied with, when it replied with a success.
    ///
    /// # Errors
    ///
    /// Why there is no body: no reply, or a reply that is not a success.
    fn get(&self, url: &str) -> impl Future<Output = Result<String, String>>;

    /// `POST` the JSON `body` to the URL.
    ///
    /// # Errors
    ///
    /// Why it was not taken: no reply, or a reply that is not a
    /// success.
    fn post(&self, url: &str, body: String) -> impl Future<Output = Result<(), String>>;
}

/// The notifications to send after a step produced something a downstream could
/// poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notifications {
    /// The address notifying: where this loom is reached.
    pub from: String,
    /// The address of each downstream to notify.
    pub to: Vec<String>,
}

/// Send each downstream of `notifications` one notification, and reply with a line for
/// each that was lost, for whoever keeps a log. A notification that is lost is not
/// sent again: the downstream's own poll brings what it missed (decision
/// 0012).
pub async fn notify(fetch: &impl Fetch, notifications: &Notifications) -> Vec<String> {
    let body = serve::notification(&notifications.from).to_string();
    let mut lost = Vec::new();
    for downstream in &notifications.to {
        let url = format!("{downstream}{NOTIFY_PATH}");
        if let Err(error) = fetch.post(&url, body.clone()).await {
            lost.push(format!("a notification to {downstream} was lost: {error}"));
        }
    }
    lost
}

/// An upstream to poll, and what is known of it.
#[derive(Debug, Clone)]
pub struct Polling {
    /// Where the upstream is asked, with no trailing slash.
    pub endpoint: String,
    /// The record types to ask it for: the ones bound for it.
    pub types: Vec<String>,
    /// How far it has been polled: the highest `producedAt` it has handed
    /// over.
    pub cursor: u64,
    /// Its manifest, once it has replied with one.
    pub manifest: Option<LoomManifest>,
}

/// What one poll of one upstream came to.
#[derive(Debug, Clone)]
pub struct Polled {
    /// Where the upstream was asked.
    pub endpoint: String,
    /// Its manifest, when it is known.
    pub manifest: Option<LoomManifest>,
    /// How far it has now been polled, once a step has kept `arrivals`.
    pub cursor: u64,
    /// What it handed over, each arriving from this upstream's address.
    pub arrivals: Vec<Arrival>,
}

/// `GET` one path under `endpoint` and read its body as JSON.
async fn get<T: DeserializeOwned>(
    fetch: &impl Fetch,
    endpoint: &str,
    path: &str,
) -> Result<T, String> {
    let body = fetch.get(&format!("{endpoint}{path}")).await?;
    serde_json::from_str(&body).map_err(|error| error.to_string())
}

/// Every envelope `manifest`'s loom produced after `since` of a type in
/// `types`. When any request fails the whole poll fails, so the cursor
/// does not pass an envelope that was never seen.
async fn fetch_records(
    fetch: &impl Fetch,
    endpoint: &str,
    manifest: &LoomManifest,
    types: &[String],
    since: u64,
) -> Result<Vec<Envelope>, String> {
    let mut envelopes = Vec::new();
    for record_type in types {
        if !manifest.produces.contains(record_type) {
            continue;
        }
        let path = format!("{RECORDS_PATH}/{record_type}?since={since}");
        envelopes.extend(get::<Vec<Envelope>>(fetch, endpoint, &path).await?);
    }
    Ok(envelopes)
}

/// Poll each of `upstreams` from its cursor for the record types bound for
/// it.
///
/// An upstream that could not be asked hands over nothing and keeps its
/// cursor. Its manifest is asked for until it has replied with one.
pub async fn poll(fetch: &impl Fetch, upstreams: Vec<Polling>) -> Vec<Polled> {
    let mut polled = Vec::with_capacity(upstreams.len());
    for upstream in upstreams {
        let Polling {
            endpoint,
            types,
            cursor,
            manifest,
        } = upstream;
        // An upstream that fails gives no envelopes, so its cursor stays
        // where it was and the next poll asks again (`LOOM-envelope-poll`).
        let manifest = match manifest {
            Some(manifest) => Some(manifest),
            None => get(fetch, &endpoint, MANIFEST_PATH).await.ok(),
        };
        let envelopes = match &manifest {
            Some(manifest) => fetch_records(fetch, &endpoint, manifest, &types, cursor)
                .await
                .unwrap_or_default(),
            None => Vec::new(),
        };
        polled.push(Polled {
            cursor: envelopes
                .iter()
                .map(|envelope| envelope.produced_at)
                .fold(cursor, u64::max),
            arrivals: envelopes
                .into_iter()
                .map(|envelope| Arrival::polled(envelope, &endpoint))
                .collect(),
            endpoint,
            manifest,
        });
    }
    polled
}
