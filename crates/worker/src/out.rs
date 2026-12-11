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
/// none of its origins, 502 when a secret the way out names is not set or
/// does not hold an address.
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
    }
}
