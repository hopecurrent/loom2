//! Polling an upstream, with the fetch left to whoever has a network.
//!
//! Polling is the host's part (`LOOM-host`): the engine does no input or
//! output, and what a poll returns is handed to `step` as arrivals. A
//! Worker fetches with the Worker's `fetch`; [`Fetch`] is that one call, so
//! everything around it is plain Rust.
//!
//! `LOOM-weave-no-orchestrator`: a loom finds another by its manifest.
//! [`poll`] reads the manifest an upstream serves, then asks
//! `GET /records/{type}?since=` for each type its own loom consumes that the
//! manifest says the upstream produces (`LOOM-envelope-poll`).
//!
//! `LOOM-weave-cycle`: an upstream that cannot be asked gives nothing and
//! keeps its cursor, so the next poll asks again from the same point, and a
//! loom may start before its upstream does.

use std::future::Future;

use loom_core::{Envelope, LoomManifest};
use loom_engine::Arrival;
use loom_engine::serve::{MANIFEST_PATH, RECORDS_PATH};
use serde::de::DeserializeOwned;

/// A way to `GET` a URL.
pub trait Fetch {
    /// The body the URL answered with, when it answered with a success.
    ///
    /// # Errors
    ///
    /// Why there is no body: no answer, or an answer that is not a success.
    fn get(&self, url: &str) -> impl Future<Output = Result<String, String>>;
}

/// An upstream to poll, and what is known of it.
#[derive(Debug, Clone)]
pub struct Polling {
    /// Where the upstream is asked, with no trailing slash.
    pub endpoint: String,
    /// How far it has been polled: the highest `producedAt` it has handed
    /// over.
    pub cursor: u64,
    /// Its manifest, once it has answered with one.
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
    /// What it handed over, each named as from this upstream.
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
/// `consumes`. When any request fails the whole poll fails, so the cursor
/// does not pass an envelope that was never seen.
async fn records(
    fetch: &impl Fetch,
    endpoint: &str,
    manifest: &LoomManifest,
    consumes: &[String],
    since: u64,
) -> Result<Vec<Envelope>, String> {
    let mut envelopes = Vec::new();
    for record_type in consumes {
        if !manifest.produces.contains(record_type) {
            continue;
        }
        let path = format!("{RECORDS_PATH}/{record_type}?since={since}");
        envelopes.extend(get::<Vec<Envelope>>(fetch, endpoint, &path).await?);
    }
    Ok(envelopes)
}

/// Poll each of `upstreams` from its cursor for the record types in
/// `consumes`.
///
/// An upstream that could not be asked hands over nothing and keeps its
/// cursor. Its manifest is asked for until it has answered with one.
pub async fn poll(fetch: &impl Fetch, consumes: &[String], upstreams: Vec<Polling>) -> Vec<Polled> {
    let mut polled = Vec::with_capacity(upstreams.len());
    for upstream in upstreams {
        let Polling {
            endpoint,
            cursor,
            manifest,
        } = upstream;
        let manifest = match manifest {
            Some(manifest) => Some(manifest),
            None => get(fetch, &endpoint, MANIFEST_PATH).await.ok(),
        };
        let envelopes = match &manifest {
            Some(manifest) => records(fetch, &endpoint, manifest, consumes, cursor)
                .await
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let name = manifest.as_ref().map(|manifest| manifest.name.clone());
        polled.push(Polled {
            cursor: envelopes
                .iter()
                .map(|envelope| envelope.produced_at)
                .fold(cursor, u64::max),
            arrivals: envelopes
                .into_iter()
                .map(|envelope| Arrival {
                    envelope,
                    upstream: name.clone(),
                })
                .collect(),
            endpoint,
            manifest,
        });
    }
    polled
}
