//! An upstream over HTTP — the poll edge of a weave.
//!
//! Polling is the host's part (`LOOM-host`): the engine does no input or
//! output, and what a poll returns is handed to `step` as arrivals.
//!
//! `LOOM-weave-no-orchestrator`: a loom finds another by its manifest. An
//! [`HttpUpstream`] is given a URL and the record types its own loom consumes.
//! It reads the manifest served there once, then polls
//! `GET /records/:type?since=` for each consumed type the manifest says that
//! loom produces (`LOOM-envelope-poll`).
//!
//! `LOOM-weave-cycle`: an upstream that cannot be reached is an
//! [`UpstreamError`], never a panic and never an empty answer. Until the
//! manifest has been read, every poll asks for it again, so a loom may start
//! before its upstream does.

use std::error::Error;
use std::fmt;
use std::time::Duration;

use loom_core::{Envelope, LoomManifest};
use serde::de::DeserializeOwned;
use tokio::sync::OnceCell;

use crate::failure::FailureKind;
use crate::http::{MANIFEST_PATH, RECORDS_PATH};

/// The reason an upstream could not be polled.
///
/// Both variants are `FailureKind::Upstream`: the cursor has not moved, so the
/// next poll asks again from the same point.
#[derive(Debug)]
pub enum UpstreamError {
    /// The upstream could not be reached.
    Unreachable {
        /// The upstream's endpoint, as the manifest names it.
        endpoint: String,
        /// Why the connection did not answer.
        cause: String,
    },
    /// The upstream did not answer in time.
    Timeout {
        /// The upstream's endpoint, as the manifest names it.
        endpoint: String,
    },
}

impl UpstreamError {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Upstream
    }
}

impl fmt::Display for UpstreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { endpoint, cause } => {
                write!(f, "upstream {endpoint} unreachable: {cause}")
            }
            Self::Timeout { endpoint } => write!(f, "upstream {endpoint} timed out"),
        }
    }
}

impl std::error::Error for UpstreamError {}

/// How long one request may take before it is [`UpstreamError::Timeout`].
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// An upstream loom, polled over HTTP.
///
/// It keeps no cursor: the caller passes `since` on every poll, so a failed
/// poll loses nothing.
#[derive(Debug)]
pub struct HttpUpstream {
    /// Where the upstream is asked, with no trailing slash.
    endpoint: String,
    /// The record types the polling loom consumes.
    consumes: Vec<String>,
    /// The longest one request may take.
    timeout: Duration,
    client: reqwest::Client,
    /// The upstream's manifest, once it has answered with one.
    manifest: OnceCell<LoomManifest>,
}

impl HttpUpstream {
    /// An upstream at `endpoint`, polled for the record types in `consumes`.
    ///
    /// Nothing is asked here. The manifest is read on the first poll, so an
    /// upstream that is not running yet does not stop its consumer starting.
    pub fn new<T: Into<String>>(
        endpoint: impl Into<String>,
        consumes: impl IntoIterator<Item = T>,
    ) -> Self {
        Self {
            endpoint: endpoint.into().trim_end_matches('/').to_string(),
            consumes: consumes.into_iter().map(Into::into).collect(),
            timeout: DEFAULT_TIMEOUT,
            client: reqwest::Client::new(),
            manifest: OnceCell::new(),
        }
    }

    /// The same upstream, giving each request at most `timeout` to answer.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Where this upstream is asked, with no trailing slash.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// `GET` one path under the endpoint and read its body as JSON.
    ///
    /// A request that ran out of time is [`UpstreamError::Timeout`]. Every
    /// other way of not getting the value — no connection, a status that is
    /// not a success, a body of another shape — is
    /// [`UpstreamError::Unreachable`], with the cause.
    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, UpstreamError> {
        let answer = async {
            self.client
                .get(format!("{}{path}", self.endpoint))
                .timeout(self.timeout)
                .send()
                .await?
                .error_for_status()?
                .json::<T>()
                .await
        };

        answer.await.map_err(|error| {
            if error.is_timeout() {
                UpstreamError::Timeout {
                    endpoint: self.endpoint.clone(),
                }
            } else {
                UpstreamError::Unreachable {
                    endpoint: self.endpoint.clone(),
                    cause: cause_of(&error),
                }
            }
        })
    }
}

/// An error and everything under it, outermost first, on one line.
fn cause_of(error: &dyn Error) -> String {
    let mut cause = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        cause.push_str(": ");
        cause.push_str(&inner.to_string());
        source = inner.source();
    }
    cause
}

impl HttpUpstream {
    /// Envelopes produced strictly after `since`, of every consumed type the
    /// upstream's manifest says it produces (`LOOM-envelope-poll`).
    ///
    /// An upstream whose manifest names none of them is asked for nothing and
    /// answers with nothing. When any request fails the whole poll fails, so
    /// the caller's cursor does not pass an envelope it never saw.
    ///
    /// # Errors
    ///
    /// An [`UpstreamError`] when the upstream could not be asked.
    pub async fn poll<R: DeserializeOwned + Send>(
        &self,
        since: u64,
    ) -> Result<Vec<Envelope<R>>, UpstreamError> {
        let manifest = self
            .manifest
            .get_or_try_init(|| self.get::<LoomManifest>(MANIFEST_PATH))
            .await?;

        let mut envelopes = Vec::new();
        for record_type in &self.consumes {
            if !manifest.produces.contains(record_type) {
                continue;
            }
            let path = format!("{RECORDS_PATH}/{record_type}?since={since}");
            envelopes.extend(self.get::<Vec<Envelope<R>>>(&path).await?);
        }
        Ok(envelopes)
    }

    /// The `name` of the upstream's manifest, once a poll has read it. It
    /// chooses the entry state of what the upstream sends (`LOOM-entry`).
    pub fn name(&self) -> Option<String> {
        self.manifest.get().map(|manifest| manifest.name.clone())
    }
}
