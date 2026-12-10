//! A request read, and a response to send, with no Worker type in either.
//!
//! [`route`] reads what a request asks of a loom: its manifest, a record
//! posted, a poll, the records it holds, or a notification. What the loom replies is the engine's to decide
//! ([`loom_engine::serve`]); what is decided here is only what the native
//! host leaves to its HTTP library, so that the same request gets the same
//! status from both: a path the loom does not serve is 404, a method a path
//! does not take is 405, a post that is not JSON is 415, JSON that does not
//! parse is 400, and JSON that is not an envelope is 422. Those replies
//! carry a line of text, not JSON, as the native host's do: the same words
//! for what is wrong, and after the colon the JSON reader's own words for
//! where, which are not always the native host's.

use loom_core::Envelope;
use loom_engine::Reply;
use loom_engine::serve::{HELD_PATH, MANIFEST_PATH, NOTIFY_PATH, RECORDS_PATH};

/// A request, as much of it as a loom reads.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    /// The method, in capitals.
    pub method: String,
    /// The path, as it was sent.
    pub path: String,
    /// The query string, without its `?`, when there is one.
    pub query: Option<String>,
    /// The `Content-Type` header, when there is one.
    pub content_type: Option<String>,
    /// The body.
    pub body: Vec<u8>,
}

impl Request {
    /// A `GET` of `target`, a path with or without a query string.
    #[must_use]
    pub fn get(target: &str) -> Self {
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path, Some(query.to_string())),
            None => (target, None),
        };
        Self {
            method: "GET".to_string(),
            path: path.to_string(),
            query,
            ..Self::default()
        }
    }

    /// A `POST` of the JSON `body` to `path`.
    #[must_use]
    pub fn post(path: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            method: "POST".to_string(),
            path: path.to_string(),
            query: None,
            content_type: Some("application/json".to_string()),
            body: body.into(),
        }
    }
}

/// A response: a status, a body, and what kind of body it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The HTTP status.
    pub status: u16,
    /// The `Content-Type` of the body; none when there is no body.
    pub content_type: Option<&'static str>,
    /// The body.
    pub body: String,
    /// The `Allow` header of a 405: the methods the path does take.
    pub allow: Option<&'static str>,
}

impl Response {
    /// A status with a line of text saying why.
    pub(crate) fn text(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: Some("text/plain; charset=utf-8"),
            body,
            allow: None,
        }
    }

    /// A status and nothing else.
    pub(crate) fn empty(status: u16, allow: Option<&'static str>) -> Self {
        Self {
            status,
            content_type: None,
            body: String::new(),
            allow,
        }
    }
}

impl From<Reply> for Response {
    fn from(reply: Reply) -> Self {
        Self {
            status: reply.status,
            content_type: Some("application/json"),
            body: reply.body.to_string(),
            allow: None,
        }
    }
}

/// What a request asks of a loom.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// `GET /.well-known/loom.json`.
    Manifest,
    /// `POST /records`, with the envelope posted.
    Submit {
        /// The envelope posted.
        envelope: Envelope,
        /// **`LOOM-side-channel`.** The state the sender sends it to, from
        /// `?state=`, percent-decoded; `None` sends it to the start.
        state: Option<String>,
    },
    /// `GET /records/{type}?since=`.
    Poll {
        /// The record type asked for.
        record_type: String,
        /// The time the records asked for were produced after.
        since: u64,
    },
    /// `GET /held/{type}`, with the record type asked for (`LOOM-http-held`).
    Held(String),
    /// `POST /notify`, with the body sent, whatever it is.
    Notify(Vec<u8>),
}

/// What `request` asks.
///
/// # Errors
///
/// The response to send when it asks nothing a loom serves, or asks it
/// wrongly.
pub fn route(request: &Request) -> Result<Route, Response> {
    let method = request.method.as_str();
    let reading = matches!(method, "GET" | "HEAD");
    let path = request.path.as_str();

    if path == MANIFEST_PATH {
        return if reading {
            Ok(Route::Manifest)
        } else {
            Err(Response::empty(405, Some("GET,HEAD")))
        };
    }
    if path == RECORDS_PATH {
        return if method == "POST" {
            read_posted_envelope(request).map(|envelope| Route::Submit {
                envelope,
                state: read_state(request.query.as_deref()),
            })
        } else {
            Err(Response::empty(405, Some("POST")))
        };
    }
    if path == NOTIFY_PATH {
        return if method == "POST" {
            Ok(Route::Notify(request.body.clone()))
        } else {
            Err(Response::empty(405, Some("POST")))
        };
    }
    if let Some(segment) = record_type_segment(path, HELD_PATH) {
        return if reading {
            Ok(Route::Held(percent_decode(segment)))
        } else {
            Err(Response::empty(405, Some("GET,HEAD")))
        };
    }
    match record_type_segment(path, RECORDS_PATH) {
        Some(_) if !reading => Err(Response::empty(405, Some("GET,HEAD"))),
        Some(segment) => Ok(Route::Poll {
            record_type: percent_decode(segment),
            since: read_since(request.query.as_deref())?,
        }),
        None => Err(Response::empty(404, None)),
    }
}

/// The record type segment of `path` under `prefix`, as sent: one segment,
/// not empty.
fn record_type_segment<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    path.strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|segment| !segment.is_empty() && !segment.contains('/'))
}

/// The envelope a `POST /records` carries.
fn read_posted_envelope(request: &Request) -> Result<Envelope, Response> {
    if !is_json(request.content_type.as_deref()) {
        return Err(Response::text(
            415,
            "Expected request with `Content-Type: application/json`".to_string(),
        ));
    }
    serde_json::from_slice(&request.body).map_err(|error| {
        if error.is_data() {
            Response::text(
                422,
                format!("Failed to deserialize the JSON body into the target type: {error}"),
            )
        } else {
            Response::text(
                400,
                format!("Failed to parse the request body as JSON: {error}"),
            )
        }
    })
}

/// Whether a `Content-Type` says the body is JSON: `application/json` or
/// `application/<anything>+json`, whatever parameters follow.
fn is_json(content_type: Option<&str>) -> bool {
    let mime = content_type
        .and_then(|value| value.split(';').next())
        .map(|mime| mime.trim().to_ascii_lowercase());
    mime.as_deref()
        .and_then(|mime| mime.strip_prefix("application/"))
        .is_some_and(|subtype| subtype == "json" || subtype.ends_with("+json"))
}

/// The `since` of a query string: 0 when it has none.
fn read_since(query: Option<&str>) -> Result<u64, Response> {
    let value = query
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| *key == "since")
        .map(|(_, value)| value)
        .next_back();
    let Some(value) = value else {
        return Ok(0);
    };
    value.parse().map_err(|error| {
        Response::text(
            400,
            format!("Failed to deserialize query string: since: {error}"),
        )
    })
}

/// The `state` of a query string, read as the native host reads a query:
/// each key and value percent-decoded with `+` a space, and a key with no
/// `=` given an empty value. `None` when it has none; of a `state` given
/// twice, the last.
fn read_state(query: Option<&str>) -> Option<String> {
    let decoded = |part: &str| percent_decode(&part.replace('+', " "));
    query
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
        .filter(|(key, _)| decoded(key) == "state")
        .map(|(_, value)| decoded(value))
        .next_back()
}

/// A path segment with its `%XX` escapes read. An escape that is not one,
/// or bytes that are not UTF-8, are left as they were sent.
fn percent_decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let escaped = (*byte == b'%')
            .then(|| segment.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(value) => {
                out.push(value);
                at += 3;
            }
            None => {
                out.push(*byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| segment.to_string())
}
