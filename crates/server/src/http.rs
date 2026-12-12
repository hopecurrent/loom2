//! The laptop's HTTP: axum carries each request to the host and its reply
//! back (decision 0035, point 2, "listen").
//!
//! What a request asks, how one is refused, the token and what the stol
//! replies are the host's, written once for every place ([`stol_host`]):
//! axum here reads a request's bytes into a [`request::Request`], hands it
//! to the host (`Fetch`), and sends back the [`request::Response`] it
//! gets. A body is read only when the host reads one (`Fetch::reads_body`),
//! a post of JSON to `/records` or a patch of JSON to a record, and no
//! further than the host's limit ([`request::BODY_LIMIT`]): a body with more is not read past it, and is
//! answered with the host's own reply to it ([`request::Response::too_large`]),
//! the reply every place gives (finding 129).

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{
        HeaderName, HeaderValue, StatusCode,
        header::{ALLOW, AUTHORIZATION, CONTENT_TYPE},
        request::Parts,
    },
    response::{IntoResponse, Response},
};
use stol_host::request;
use stol_host::serve;
use stol_host::threading::CHALLENGE;

pub use stol_host::serve::{MANIFEST_PATH, RECORDS_PATH, SubmitError, WEAVE_PATH};

/// What axum hands each request to: the host, behind its lock.
pub(crate) trait Fetch: Send + Sync {
    /// Whether the host reads the body of `request`, whose body is not
    /// read yet.
    fn reads_body(&self, request: &request::Request) -> bool;

    /// The host's reply to `request`.
    fn fetch(&self, request: &request::Request) -> request::Response;
}

/// The router that hands every request to `host`: it has no route of its
/// own.
pub(crate) fn router(host: Arc<dyn Fetch>) -> Router {
    Router::new().fallback(answer).with_state(host)
}

/// Any request: its bytes read, handed to the host, and its reply sent.
async fn answer(State(host): State<Arc<dyn Fetch>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let mut read = read(&parts, Vec::new());
    if host.reads_body(&read) {
        match to_bytes(body, request::BODY_LIMIT).await {
            Ok(body) => read.body = body.to_vec(),
            // Past the limit, or a body that stopped arriving: the rest is
            // not read, and nothing is handed to the host.
            Err(_) => return send(request::Response::too_large()),
        }
    }
    send(host.fetch(&read))
}

/// The request as `stol-host` reads one. A header that is not UTF-8 is
/// read with what is not replaced.
fn read(parts: &Parts, body: Vec<u8>) -> request::Request {
    let header = |name: &str| {
        parts
            .headers
            .get(name)
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
    };
    request::Request {
        method: parts.method.as_str().to_string(),
        path: parts.uri.path().to_string(),
        query: parts.uri.query().map(str::to_string),
        content_type: header(CONTENT_TYPE.as_str()),
        authorization: header(AUTHORIZATION.as_str()),
        idempotency_key: header(serve::IDEMPOTENCY_KEY),
        body,
    }
}

/// The response as axum sends it: its status, its headers and its body.
fn send(response: request::Response) -> Response {
    let mut sent = Body::from(response.body).into_response();
    *sent.status_mut() =
        StatusCode::from_u16(response.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let headers = sent.headers_mut();
    let named = [
        (CONTENT_TYPE, response.content_type),
        (ALLOW, response.allow),
        (HeaderName::from_static(CHALLENGE.0), response.challenge),
    ];
    for (name, value) in named {
        if let Some(value) = value {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    sent
}
