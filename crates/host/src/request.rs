//! A request read, and a response to send, with no type of any HTTP
//! library in either.
//!
//! [`route`] reads what a request asks of a stol: its manifest, its weave,
//! a record posted, the records it holds, or one of them read, patched or
//! deleted (decision 0044). What the stol replies is
//! [`serve`](crate::serve)'s to decide; what is decided here is what a
//! request asks, and how it is refused when it asks wrongly, so that the
//! same request gets the same status from every host (decision 0035, point
//! 4): a path the stol does not serve is 404, a method a path does not take
//! is 405, a post or a patch that is not JSON is 415, one whose body is
//! past [`BODY_LIMIT`] is 413 ([`Response::too_large`]), JSON that does not
//! parse is 400, and so is a record ID that is not UTF-8 once its escapes are
//! read. Those replies carry a line of text, not JSON: the words for what is
//! wrong, and after the colon where.

use crate::Reply;
use crate::serve::{HEALTH_PATH, HEALTH_TYPE, MANIFEST_PATH, RECORDS_PATH, WEAVE_PATH};
use serde_json::Value;

/// The most the body of a post or a patch may be, in bytes: 2 MiB. One of
/// JSON whose body is more is answered 413 ([`Response::too_large`]) in every place
/// (finding 129). A place that reads a body as it arrives reads no more
/// than this, and answers [`Response::too_large`] itself when there is
/// more: that is the one reply, not a choice of its own.
pub const BODY_LIMIT: usize = 2 * 1024 * 1024;

/// A request, as much of it as a stol reads.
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
    /// The `Authorization` header, when there is one.
    pub authorization: Option<String>,
    /// The `Idempotency-Key` header, when there is one (`STOL-arrival`).
    pub idempotency_key: Option<String>,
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
        Self::sending("POST", path, body)
    }

    /// A `PATCH` of the JSON `body` to `path`.
    #[must_use]
    pub fn patch(path: &str, body: impl Into<Vec<u8>>) -> Self {
        Self::sending("PATCH", path, body)
    }

    /// A `DELETE` of `path`.
    #[must_use]
    pub fn delete(path: &str) -> Self {
        Self {
            method: "DELETE".to_string(),
            ..Self::get(path)
        }
    }

    /// `method` sent to `path` with the JSON `body`.
    fn sending(method: &str, path: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            method: method.to_string(),
            path: path.to_string(),
            content_type: Some("application/json".to_string()),
            body: body.into(),
            ..Self::default()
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
    /// The `WWW-Authenticate` header of a 401: the scheme the token is sent
    /// with, `Bearer`.
    pub challenge: Option<&'static str>,
}

impl Response {
    /// A status with a line of text saying why.
    #[must_use]
    pub fn text(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: Some("text/plain; charset=utf-8"),
            body,
            allow: None,
            challenge: None,
        }
    }

    /// A status and nothing else.
    #[must_use]
    pub fn empty(status: u16, allow: Option<&'static str>) -> Self {
        Self {
            status,
            content_type: None,
            body: String::new(),
            allow,
            challenge: None,
        }
    }
}

impl Response {
    /// The reply to a post whose body is more than [`BODY_LIMIT`]: 413, in
    /// the words the laptop has always said it with.
    #[must_use]
    pub fn too_large() -> Self {
        Self::text(
            413,
            "Failed to buffer the request body: length limit exceeded".to_string(),
        )
    }

    /// `GET /weave`, as replied to: 200 and the weave, the bytes the host
    /// was handed, sent as they are, as JSON; 404 with a JSON error body
    /// from a host handed a stol's parts and no weave's bytes.
    #[must_use]
    pub fn weave(written: Option<&str>) -> Self {
        match written {
            Some(written) => Self {
                body: written.to_string(),
                ..Reply::refused(200, "").into()
            },
            None => Reply::refused(404, "this stol was handed its parts, and no weave").into(),
        }
    }

    /// The health reply, sent as `application/health+json`.
    #[must_use]
    pub fn health(reply: Reply) -> Self {
        Self {
            content_type: Some(HEALTH_TYPE),
            ..reply.into()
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
            challenge: None,
        }
    }
}

/// What a request asks of a stol.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// `GET /.well-known/stol.json`.
    Manifest,
    /// `POST /records`, with the record posted.
    Submit {
        /// The body posted, which is the record.
        body: Value,
        /// The post's `Idempotency-Key` header, as it was sent.
        key: Option<String>,
        /// **`STOL-side-channel`.** The state the sender sends it to, from
        /// `?state=`, percent-decoded; `None` sends it to the start.
        state: Option<String>,
    },
    /// `GET /records`: every record the stol holds, or those in one state
    /// (`STOL-http-held`).
    Records {
        /// The state asked for, from `?state=`, read as a post's is;
        /// `None` asks for every record.
        state: Option<String>,
    },
    /// `PATCH /records/{id}`: fields of the record held under `id` changed
    /// (`STOL-patch`).
    Patch {
        /// The ID asked for, percent-decoded.
        id: String,
        /// The body sent, which is the patch.
        body: Value,
    },
    /// `DELETE /records/{id}`: the record held under `id` is no longer
    /// held (`STOL-delete`).
    Delete {
        /// The ID asked for, percent-decoded.
        id: String,
    },
    /// `GET /weave`: the weave the stol runs, as it was handed it.
    Weave,
    /// `GET /health`: that the stol is running, and what it is (decision
    /// 0025).
    Health,
    /// `GET /records/{id}`: the record held under `id`, with its log
    /// (decision 0025, point 7).
    Record {
        /// The ID asked for, percent-decoded.
        id: String,
    },
}

/// What `request` asks.
///
/// # Errors
///
/// The response to send when it asks nothing a stol serves, or asks it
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
        let state = read_state(request.query.as_deref());
        return match method {
            "POST" => read_posted(request).map(|body| Route::Submit {
                body,
                key: request.idempotency_key.clone(),
                state,
            }),
            "GET" | "HEAD" => Ok(Route::Records { state }),
            _ => Err(Response::empty(405, Some("GET,HEAD,POST"))),
        };
    }
    if path == HEALTH_PATH {
        return if reading {
            Ok(Route::Health)
        } else {
            Err(Response::empty(405, Some("GET,HEAD")))
        };
    }
    if path == WEAVE_PATH {
        return if reading {
            Ok(Route::Weave)
        } else {
            Err(Response::empty(405, Some("GET,HEAD")))
        };
    }
    // One segment after `/records/`: a record's ID. Nothing produced is
    // served, so a deeper path is not served at all (`STOL-no-produce`).
    if let Some(id) = path
        .strip_prefix(RECORDS_PATH)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|id| !id.is_empty() && !id.contains('/'))
    {
        return match method {
            "GET" | "HEAD" => read_id(id).map(|id| Route::Record { id }),
            "PATCH" => {
                let id = read_id(id)?;
                read_posted(request).map(|body| Route::Patch { id, body })
            }
            "DELETE" => read_id(id).map(|id| Route::Delete { id }),
            _ => Err(Response::empty(405, Some("GET,HEAD,PATCH,DELETE"))),
        };
    }
    Err(Response::empty(404, None))
}

/// The JSON a `POST /records` or a `PATCH /records/{id}` carries: 415 when it is not said to be
/// JSON, 413 when its body is past [`BODY_LIMIT`], 400 when it does not
/// parse.
fn read_posted(request: &Request) -> Result<Value, Response> {
    if !is_json(request.content_type.as_deref()) {
        return Err(Response::text(
            415,
            "Expected request with `Content-Type: application/json`".to_string(),
        ));
    }
    // After its kind, so a post that is not JSON is 415 whatever its length.
    if request.body.len() > BODY_LIMIT {
        return Err(Response::too_large());
    }
    serde_json::from_slice(&request.body).map_err(|error| {
        Response::text(
            400,
            format!("Failed to parse the request body as JSON: {error}"),
        )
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

/// The record ID a path names, its `%XX` escapes read. One that is not
/// UTF-8 once they are read is not understood: 400, in words, as the
/// owner chose (2026-12-11).
fn read_id(segment: &str) -> Result<String, Response> {
    String::from_utf8(unescaped(segment)).map_err(|_| {
        Response::text(
            400,
            format!(
                "Failed to read the record ID in the path: {segment} is not UTF-8 once its escapes are read"
            ),
        )
    })
}

/// A path segment with its `%XX` escapes read. An escape that is not one,
/// or bytes that are not UTF-8, are left as they were sent.
fn percent_decode(segment: &str) -> String {
    String::from_utf8(unescaped(segment)).unwrap_or_else(|_| segment.to_string())
}

/// The bytes of a segment with its `%XX` escapes read. An escape that is
/// not one is left as it was sent.
fn unescaped(segment: &str) -> Vec<u8> {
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
    out
}
