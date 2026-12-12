//! The ways out of a command's container that the deployment names
//! (decision 0031, point 3).
//!
//! A command's container is started with the internet off. Beside the model
//! API and the git host, the deployment may list more ways out in the
//! Worker's variable `WAYS_OUT`, JSON:
//!
//! ```json
//! [{ "at": "http://memory.stoe.internal",
//!    "to": "CLICKHOUSE_LOOM_URL", "bearer": "CLICKHOUSE_LOOM_TOKEN" }]
//! ```
//!
//! `at` is an origin that exists only inside the container. `to` names the
//! Worker's secret that holds the address it leads to, and `bearer` the one
//! that holds the key. A request the container sends to `at` goes on to that
//! address, its path and query kept, with `Authorization: Bearer <the key>`
//! in place of whatever it carried. Neither secret is in the container, and
//! no message here holds either value: a message names the secret.
//!
//! Three limits hold the key and the address in (issue 246):
//!
//! - The address must be `https://`, so the key never travels in the clear;
//!   `http://` is taken only to `localhost`, `127.0.0.1` or `[::1]`, a stand-in
//!   on the same machine.
//! - A request whose path has a `..` part, read after its `%` escapes are
//!   decoded, is refused with 403 before anything is sent, so a request does
//!   not reach outside a path the address holds (`https://host/prefix`).
//! - A redirect is not followed, and its `Location` is not handed back
//!   ([`withheld`]), as it may show the address.
//!
//! [`ways_out`] reads the variable and [`onward`] judges one request. Both
//! are pure functions over strings, as [`crate::git`] is, so a native test
//! holds every case; `runner/index.js` calls them and the platform.

use serde_json::Value;

/// One way out of a container: where it is inside, and the names of the
/// secrets that say where it leads and with what key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayOut {
    /// The origin inside the container, as `http://memory.stoe.internal`,
    /// with no trailing slash.
    pub at: String,
    /// The name of the secret that holds the address it leads to.
    pub to: String,
    /// The name of the secret that holds the key.
    pub bearer: String,
}

/// Where a request goes on to, and the credential it carries there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Onward {
    /// The address the secret `to` holds, with the request's path and
    /// query.
    pub url: String,
    /// The value of the `Authorization` header: `Bearer <the key>`.
    pub authorization: String,
}

/// Why a request does not go on: the status to answer with, and a reason
/// that names secrets and never holds their values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// 403 for a request that is not to a way out, 502 for a way out that
    /// cannot be taken, 500 for a `WAYS_OUT` that cannot be read.
    pub status: u16,
    /// Why, in one line.
    pub reason: String,
}

/// The ways out `WAYS_OUT` lists. Unset, empty or `[]` is none.
///
/// # Errors
///
/// What is wrong with it: not JSON, not a list, an item that is not an
/// object with `at`, `to` and `bearer`, an `at` that is not an origin, or
/// two ways out at one origin.
pub fn ways_out(text: &str) -> Result<Vec<WayOut>, String> {
    let said = |what: String| format!("WAYS_OUT: {what}");
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let document: Value =
        serde_json::from_str(text).map_err(|error| said(format!("is not JSON: {error}")))?;
    let Value::Array(items) = document else {
        return Err(said("is not a list".to_string()));
    };
    let mut ways: Vec<WayOut> = Vec::new();
    for (number, item) in items.iter().enumerate() {
        let way = one(item).map_err(|what| said(format!("item {number}: {what}")))?;
        if ways.iter().any(|known| known.at == way.at) {
            return Err(said(format!(
                "item {number}: a second way out at {}",
                way.at
            )));
        }
        ways.push(way);
    }
    Ok(ways)
}

/// One item of `WAYS_OUT`.
fn one(item: &Value) -> Result<WayOut, String> {
    let Value::Object(fields) = item else {
        return Err("is not an object".to_string());
    };
    if let Some(other) = fields
        .keys()
        .find(|key| !["at", "to", "bearer"].contains(&key.as_str()))
    {
        return Err(format!("{other} is not one of at, to and bearer"));
    }
    let text = |key: &str| match fields.get(key) {
        Some(Value::String(value)) if !value.trim().is_empty() => Ok(value.trim().to_string()),
        Some(_) => Err(format!("{key} is not a string with something in it")),
        None => Err(format!("{key} is missing")),
    };
    let at = text("at")?;
    let origin = origin(&at).ok_or_else(|| {
        format!("at, {at:?}, is not an origin: http:// or https:// and a host, and no path")
    })?;
    Ok(WayOut {
        at: origin,
        to: text("to")?,
        bearer: text("bearer")?,
    })
}

/// `at` as an origin, lower case and with no trailing slash, or `None` when
/// it is not one.
fn origin(at: &str) -> Option<String> {
    let at = at.strip_suffix('/').unwrap_or(at).to_ascii_lowercase();
    let host = at
        .strip_prefix("http://")
        .or_else(|| at.strip_prefix("https://"))?;
    let fit = !host.is_empty() && !host.contains(['/', '?', '#', '@', ' ']);
    fit.then_some(at)
}

/// Where a request to `url` goes on to, with what credential.
///
/// `text` is `WAYS_OUT`, and `secret` gives the value of the Worker's
/// secret by its name, or `None` when it is not set.
///
/// # Errors
///
/// A [`Refusal`]: 500 when `WAYS_OUT` cannot be read, 403 when `url` is at
/// none of its origins or its path has a `..` part, 502 when a secret the
/// way out names is not set, does not hold an address, or holds a plain
/// `http://` one to a host other than this machine.
pub fn onward(
    text: &str,
    url: &str,
    secret: impl Fn(&str) -> Option<String>,
) -> Result<Onward, Refusal> {
    let refused = |status, reason| Refusal { status, reason };
    let ways = ways_out(text).map_err(|reason| refused(500, reason))?;
    let lower = url.to_ascii_lowercase();
    let (way, rest) = ways
        .iter()
        .find_map(|way| {
            let rest = lower.strip_prefix(&way.at)?;
            let at_end = rest.is_empty() || rest.starts_with(['/', '?']);
            // The path and query as they were written, not lowered.
            if at_end {
                Some((way, url.get(way.at.len()..)?))
            } else {
                None
            }
        })
        .ok_or_else(|| refused(403, "not one of the ways out".to_string()))?;
    if climbs(rest) {
        return Err(refused(
            403,
            format!("the path asked of the way out at {} has a .. part", way.at),
        ));
    }
    let set = |name: &str| {
        secret(name)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                refused(
                    502,
                    format!(
                        "the way out at {} needs the secret {name}, which is not set",
                        way.at
                    ),
                )
            })
    };
    let address = set(&way.to)?;
    let key = set(&way.bearer)?;
    let address = address.trim_end_matches('/');
    let to_a_server = ["http://", "https://"].iter().any(|scheme| {
        address
            .get(..scheme.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
            && address.len() > scheme.len()
    });
    if !to_a_server {
        return Err(refused(
            502,
            format!(
                "the secret {} does not hold an http or https address",
                way.to
            ),
        ));
    }
    if !in_the_clear_only_here(address) {
        return Err(refused(
            502,
            format!(
                "the secret {} holds an http address: the key is sent only over https, \
                 or over http to localhost, 127.0.0.1 or [::1]",
                way.to
            ),
        ));
    }
    let rest = if rest.is_empty() { "/" } else { rest };
    let rest = if rest.starts_with('?') {
        format!("/{rest}")
    } else {
        rest.to_string()
    };
    Ok(Onward {
        url: format!("{address}{rest}"),
        authorization: format!("Bearer {key}"),
    })
}

/// Whether the header `name` of a way out's answer is kept from the
/// container: `Location`, which a redirect or a `201` carries, may show the
/// address the secret holds, and a host never says it (decision 0031,
/// point 2).
pub fn withheld(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("location")
}

/// Whether `address`, which starts with `http://` or `https://`, may carry
/// the key: `https://` anywhere, `http://` only to this machine.
fn in_the_clear_only_here(address: &str) -> bool {
    let plain = address
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case("http://"));
    if !plain {
        return true;
    }
    let authority = address
        .get(7..)
        .unwrap_or_default()
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    // `[::1]:8787` or `localhost:8787`: the host is what comes before the
    // port. A user before an `@` is not this machine's host, so it is not
    // let through.
    let host = if authority.starts_with('[') {
        authority.split_inclusive(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    let port = authority.get(host.len()..).unwrap_or_default();
    let port_fits = port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|digits| digits.chars().all(|digit| digit.is_ascii_digit()));
    ["localhost", "127.0.0.1", "[::1]"].contains(&host) && port_fits
}

/// Whether the path of `rest`, a request's path and query, has a `..` part
/// once its `%` escapes are decoded. A `\` parts a path as `/` does, as
/// `fetch` reads an `https` address.
fn climbs(rest: &str) -> bool {
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    decoded(path).split(['/', '\\']).any(|part| part == "..")
}

/// `text` with each `%` and two hex digits decoded; any other `%` is kept.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let hex = |offset: usize| {
            bytes
                .get(at + offset)
                .and_then(|digit| char::from(*digit).to_digit(16))
        };
        match (byte, hex(1), hex(2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(u8::try_from(high * 16 + low).unwrap_or(b'%'));
                at += 3;
            }
            _ => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// [`ways_out`] and [`onward`], for the JavaScript that stands between a
/// container and the ways out. A class, as `GitRule` is, because a class
/// is what the Worker's build exports by name.
#[cfg(target_arch = "wasm32")]
mod wasm {
    use worker::js_sys::Function;
    use worker::wasm_bindgen::{self, JsValue, prelude::wasm_bindgen};

    /// The ways out the deployment names.
    #[wasm_bindgen]
    pub struct WayOutRule;

    #[wasm_bindgen]
    impl WayOutRule {
        /// The origins inside the container that `WAYS_OUT` lists, or why it
        /// cannot be read.
        pub fn origins(text: &str) -> Result<Vec<String>, String> {
            super::ways_out(text).map(|ways| ways.into_iter().map(|way| way.at).collect())
        }

        /// [`super::onward`] as JSON: `{ "url", "authorization" }` when the
        /// request goes on, `{ "status", "reason" }` when it does not.
        /// `secret` is called with a secret's name and gives its value, or
        /// nothing.
        pub fn onward(text: &str, url: &str, secret: &Function) -> String {
            let lookup = |name: &str| {
                secret
                    .call1(&JsValue::NULL, &JsValue::from_str(name))
                    .ok()
                    .and_then(|value| value.as_string())
            };
            let said = match super::onward(text, url, lookup) {
                Ok(onward) => serde_json::json!({
                    "url": onward.url,
                    "authorization": onward.authorization,
                }),
                Err(refusal) => serde_json::json!({
                    "status": refusal.status,
                    "reason": refusal.reason,
                }),
            };
            said.to_string()
        }

        /// [`super::withheld`]: whether a header of the answer is kept from
        /// the container.
        pub fn withheld(name: &str) -> bool {
            super::withheld(name)
        }
    }
}
